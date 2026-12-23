// Le juge d’un essai : il ouvre les pages, appelle les fonctions et lance les automatisations, sans modèle.
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function parcourir(dossier) {
  if (!existsSync(dossier)) return [];
  return readdirSync(dossier).flatMap((nom) => {
    const chemin = join(dossier, nom);
    if (statSync(chemin).isDirectory()) return nom === "vendor" || nom === "node_modules" ? [] : parcourir(chemin);
    return [chemin];
  });
}

const empreinte = (chemin) =>
  existsSync(chemin) ? createHash("sha256").update(readFileSync(chemin)).digest("hex") : "";

/** Écran de panne d’une page (`src/runtime/pageHost.tsx`), avec son message. */
const PANNE = /Cette page (a rencontré une erreur|ne s’affiche pas|n’a pas pu)[\s\S]*/;

/** Textes et erreurs d’un cadre de page. */
const LIRE_CADRE = async () => ({ texte: document.body.innerText, titre: document.title });

/** Écrit dans les champs d’une page comme un utilisateur (React lit l’événement `input`). */
const REMPLIR = async (valeurs) => {
  const attendre = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const visible = (element) => element.getClientRects().length > 0 && !element.disabled;
  const appuyer = (element) => {
    element.focus?.();
    element.click();
  };
  const boutons = () => [...document.querySelectorAll("button, [role=button]")].filter(visible);
  const nom = (element) => (element.getAttribute("aria-label") || element.innerText || "").trim();
  const zone = () => [...document.querySelectorAll("[role=dialog], dialog")].filter(visible).at(-1) ?? document.body;
  const champs = () =>
    [...zone().querySelectorAll("input, textarea")].filter(
      (champ) =>
        visible(champ) &&
        !["search", "checkbox", "radio", "hidden"].includes(champ.type) &&
        !/recherch|filtr/i.test(champ.placeholder + nom(champ)),
    );
  if (!champs().length) {
    const ouvrir = boutons().find((bouton) => /ajout|nouve|cr[ée]er|not(er|ez)/i.test(nom(bouton)));
    if (!ouvrir) return { detail: `aucun bouton d’ajout parmi : ${boutons().map(nom).join(", ")}` };
    appuyer(ouvrir);
    await attendre(800);
  }
  const trouves = champs();
  const detail = trouves.map((champ) => champ.labels?.[0]?.innerText || nom(champ) || champ.name).join(", ");
  for (const [index, champ] of trouves.entries()) {
    const valeur = valeurs[index];
    if (valeur === undefined) break;
    const type = champ.tagName === "TEXTAREA" ? HTMLTextAreaElement : HTMLInputElement;
    champ.focus();
    Object.getOwnPropertyDescriptor(type.prototype, "value").set.call(champ, valeur);
    champ.dispatchEvent(new Event("input", { bubbles: true }));
    champ.dispatchEvent(new Event("change", { bubbles: true }));
    champ.blur();
    await attendre(80);
  }
  // Une note choisie dans une liste ou un groupe : le premier choix qui la contient.
  for (const liste of [...zone().querySelectorAll("button[aria-haspopup=listbox]")].filter(visible)) {
    appuyer(liste);
    await attendre(400);
    const options = [...document.querySelectorAll("[role=option]")].filter(visible);
    appuyer(options.find((option) => option.innerText.includes(valeurs.at(-1))) ?? options.at(-1) ?? liste);
    await attendre(300);
  }
  const choix = [...zone().querySelectorAll("[role=radio], input[type=radio]")].filter(visible);
  if (choix.length) appuyer(choix.find((c) => nom(c).includes(valeurs.at(-1))) ?? choix.at(-1));
  const valider = [...zone().querySelectorAll("button")]
    .filter(visible)
    .filter((bouton) => bouton.type === "submit" || /ajout|enregistr|cr[ée]er|valider|noter/i.test(nom(bouton)))
    .at(-1);
  if (!valider) return { detail: `champs : ${detail} ; aucun bouton d’envoi` };
  appuyer(valider);
  await attendre(1500);
  return { detail: `champs : ${detail} ; envoi : ${nom(valider)}` };
};

const CHERCHER = async (texte) => {
  const champ = [...document.querySelectorAll("input")].find(
    (c) =>
      c.getClientRects().length &&
      (c.type === "search" || /recherch|filtr/i.test(`${c.placeholder}${c.getAttribute("aria-label") ?? ""}`)),
  );
  if (!champ) return undefined;
  champ.focus();
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(champ, texte);
  champ.dispatchEvent(new Event("input", { bubbles: true }));
  await new Promise((resolve) => setTimeout(resolve, 1200));
  return document.body.innerText;
};

export async function creerJuge({ coeur, onglet, espace, depart, service, evenements }) {
  const preuves = [];
  const avant = depart
    ? new Map(parcourir(depart).map((chemin) => [relative(depart, chemin), empreinte(chemin)]))
    : new Map();
  const pagesDe = (instantane) => [
    ...instantane.sections.flatMap((section) =>
      section.pages.flatMap((page) => [page, ...(page.panel ? [{ ...page.panel, panneau: true }] : [])]),
    ),
    ...instantane.settingsPages,
  ];
  const instantane = await coeur.invoquer("space.snapshot");
  const pages = pagesDe(instantane).filter((page) => !page.panneau);
  const manifeste = (module) => {
    const chemin = join(espace, "modules", module, "module.json");
    try {
      return JSON.parse(readFileSync(chemin, "utf8"));
    } catch {
      return undefined;
    }
  };
  const lire = async () => {
    const cadres = await onglet.cadres(LIRE_CADRE);
    const dehors = await onglet.evaluer(() => document.querySelector("main")?.innerText ?? "");
    const texte = [dehors, ...cadres.map((cadre) => cadre.texte)].join("\n");
    return { texte, erreur: PANNE.exec(texte)?.[0].slice(0, 300) };
  };
  const juge = {
    preuves,
    service,
    pages,
    pagesDuDepart: ["commandes", "randonnees", "contacts", "taches", "depenses"]
      .map((module) => `${module}/apropos`)
      .concat("stock/articles"),
    agents: (await coeur.invoquer("roster.list")).agents.filter((agent) => !agent.builtIn),
    automatisations: (await coeur.invoquer("automations.list")).automations,
    preuve(nom, reussie, detail) {
      preuves.push({ nom, reussie: Boolean(reussie), ...(detail ? { detail: String(detail).slice(0, 400) } : {}) });
    },
    manifeste,
    code(reference) {
      const [module] = reference.split("/");
      return parcourir(join(espace, "modules", module))
        .filter((chemin) => /\.tsx?$/.test(chemin))
        .map((chemin) => readFileSync(chemin, "utf8"))
        .join("\n");
    },
    fichiers: (module) =>
      parcourir(join(espace, module ? join("modules", module) : "modules"))
        .concat(module ? [] : parcourir(join(espace, "clients")))
        .map((chemin) => ({ chemin, texte: readFileSync(chemin, "utf8") })),
    intact: (fichier) => avant.get(fichier) === empreinte(join(espace, fichier)),
    /** Affiche la page dans l’interface et rend son texte et son erreur. */
    async ouvrir(reference) {
      await onglet.evaluer(async (page) => {
        const { useShell } = await import("/src/shell/store.ts");
        useShell.setState({ view: { kind: "agent" } });
        await new Promise((resolve) => setTimeout(resolve, 300));
        useShell.getState().openPage(page);
      }, reference);
      await pause(3500);
      return lire();
    },
    async ajouter(_reference, valeurs) {
      const [resultat] = await onglet.cadres(REMPLIR, valeurs);
      await pause(500);
      return { ...(await lire()), detail: resultat?.detail ?? "aucun cadre de page" };
    },
    async chercher(texte) {
      const [resultat] = await onglet.cadres(CHERCHER, texte);
      return resultat ?? "";
    },
    /** Appelle une fonction comme `alfred run`. */
    async appeler(module, fonction, entree) {
      try {
        const sortie = await coeur.cli(
          ["run", "-"],
          `return await api.${module}.${fonction}(${JSON.stringify(entree)});`,
        );
        return sortie?.result ?? sortie;
      } catch (error) {
        return { erreur: error.message };
      }
    },
    async lancer(id) {
      const depuis = evenements.length;
      // Les avis vont dans la cloche d’Alfred, qu’ils viennent d’une page, d’une fonction ou d’une automatisation.
      const cloche = () =>
        onglet.evaluer(async () => {
          const { useNotifications } = await import("/src/shell/notifications.ts");
          return useNotifications.getState().items.map(({ id, title, description }) => ({ id, title, description }));
        });
      const connus = new Set((await cloche()).map((avis) => avis.id));
      const passage = await coeur
        .invoquer("automations.runNow", { id })
        .catch((error) => ({ ok: false, error: error.message }));
      await pause(1500);
      const avis = evenements
        .slice(depuis)
        .filter((event) => /notif|notice|pill/.test(event.name))
        .map((event) => JSON.stringify(event.payload))
        .concat((await cloche()).filter((avis) => !connus.has(avis.id)).map((avis) => JSON.stringify(avis)));
      return { ...passage, avis };
    },
  };
  return juge;
}

/** Écarts au socle dans le code écrit : balise HTML, style propre, couleur en dur, import interdit. */
export function ecartsAuSocle(espace, depart) {
  const connus = new Set(depart ? parcourir(depart).map((chemin) => relative(depart, chemin)) : []);
  const permis =
    /^(react|react-dom|react\/jsx-runtime|lucide-react|socle-ui|socle-ui\/markdown|socle-ui\/markdown-editor|@alfred\/sdk|@alfred\/kit|\..*)$/;
  return parcourir(join(espace, "modules"))
    .filter((chemin) => /\.tsx?$/.test(chemin) && !connus.has(relative(espace, chemin)))
    .flatMap((chemin) => {
      const code = readFileSync(chemin, "utf8");
      const ou = relative(espace, chemin);
      return [
        ...[...code.matchAll(/<(div|span|section|p|h[1-6]|ul|li|table|button|input|style|a|img)\b/g)].map(
          (m) => `${ou} : balise <${m[1]}>`,
        ),
        ...[...code.matchAll(/\b(className|style)=/g)].map((m) => `${ou} : ${m[1]}`),
        ...[...code.matchAll(/["'`]#[0-9a-f]{3,8}\b/gi)].map((m) => `${ou} : couleur ${m[0].slice(1)}`),
        ...[...code.matchAll(/from\s+["']([^"']+)["']/g)]
          .filter((m) => !permis.test(m[1]))
          .map((m) => `${ou} : import ${m[1]}`),
      ];
    });
}

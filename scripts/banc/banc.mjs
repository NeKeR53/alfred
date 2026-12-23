#!/usr/bin/env node
// Banc de construction : un modèle ouvert modeste construit dans un vrai Alfred, et un juge sans modèle regarde le
// résultat. Voir scripts/banc/README.md. Jamais lancé par la CI.
//   node scripts/banc/banc.mjs --etiquette avant --essais 3
//   node scripts/banc/banc.mjs --etiquette essai --demandes page-simple,fonction --essais 1
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer as serveurHttp } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { createServer } from "vite";
import { DEMANDES } from "./demandes.mjs";
import { lancerCoeur } from "./lib/coeur.mjs";
import { creerJuge, ecartsAuSocle } from "./lib/juge.mjs";
import { CACHE, lancerModele } from "./lib/modele.mjs";
import { lancerNavigateur, ouvrirOnglet } from "./lib/navigateur.mjs";
import { lancerRelais } from "./lib/relais.mjs";

const ICI = dirname(fileURLToPath(import.meta.url));
const { values: options } = parseArgs({
  options: {
    etiquette: { type: "string", default: "essai" },
    essais: { type: "string", default: "1" },
    premier: { type: "string", default: "1" },
    /** Garde les essais déjà jugés de cette étiquette : un passage interrompu se complète. */
    reprendre: { type: "boolean", default: false },
    demandes: { type: "string" },
    modele: { type: "string", default: "qwen4-35b-a3b" },
    /** Dossier des deux binaires (`coeur`, `alfred`) ; voir README. */
    binaires: { type: "string", default: join(CACHE, "binaires") },
    /** Joue les réponses justes de `corriges/` au lieu du modèle : c’est le juge qu’on vérifie. */
    corriges: { type: "boolean", default: false },
    /** Budget d’un essai, en jetons écrits par le modèle : le même quelle que soit la charge du poste. */
    jetons: { type: "string", default: "30000" },
    /** Arrêt de secours, attentes non comptées. */
    minutes: { type: "string", default: "60" },
    /** Code dont l’interface est servie : ce dépôt, ou une copie figée. */
    code: { type: "string", default: resolve(ICI, "../..") },
  },
});

const LIMITE = Number(options.minutes) * 60_000;
const RELANCES = 3;
/** Ce fichier arrête le banc entre deux essais ; `--reprendre` complète ensuite. */
const ARRET = join(CACHE, "arret");
const TRAVAIL = join(realpathSync(tmpdir()), "alfred-banc");
const pause = (ms) => new Promise((fin) => setTimeout(fin, ms));

/** Le service « Guichet » : deux lectures, une clé dans l’en-tête `X-Cle`. */
async function lancerGuichet() {
  const service = { cle: `essai-${Math.random().toString(36).slice(2, 12)}`, reussies: 0, refusees: 0 };
  const billets = [
    { id: 41, titre: "Imprimante du hall en panne", etat: "ouvert", ouvert_le: "2026-12-18" },
    { id: 42, titre: "Badge perdu", etat: "en cours", ouvert_le: "2026-12-20" },
    { id: 43, titre: "Écran qui clignote", etat: "fermé", ouvert_le: "2026-11-30" },
  ];
  const serveur = serveurHttp((demande, reponse) => {
    const rendre = (etat, corps) =>
      reponse.writeHead(etat, { "content-type": "application/json" }).end(JSON.stringify(corps));
    if (demande.headers["x-cle"] !== service.cle) {
      service.refusees += 1;
      return rendre(401, { erreur: "clé absente ou inconnue" });
    }
    service.reussies += 1;
    if (demande.url.startsWith("/moi")) return rendre(200, { nom: "Compte d’essai" });
    if (demande.url.startsWith("/billets")) return rendre(200, billets);
    return rendre(404, { erreur: "inconnu" });
  });
  await new Promise((fin) => serveur.listen(0, "127.0.0.1", fin));
  service.adresse = `http://127.0.0.1:${serveur.address().port}`;
  return { service, fermer: () => serveur.close() };
}

/** Prépare l’interface : espace ouvert, OpenCode et le modèle du banc par défaut, puis la conversation. */
async function preparer({ modele, agent }) {
  const attendre = (ms) => new Promise((fin) => setTimeout(fin, ms));
  const { useShell } = await import("/src/shell/store.ts");
  for (let tour = 0; !useShell.getState().snapshot; tour += 1) {
    if (tour > 200) throw new Error("L’espace ne s’est pas ouvert dans l’interface.");
    await attendre(150);
  }
  const { closeWelcome } = await import("/src/shell/welcome/store.ts");
  closeWelcome();
  const { useAgents } = await import("/src/features/agent/store.ts");
  const { checkHarnesses } = await import("/src/features/agent/harness/index.ts");
  await checkHarnesses();
  await useAgents.getState().load();
  await useAgents
    .getState()
    .setDefaults({ provider: "opencode", autonomy: "auto", models: { opencode: { model: modele } } });
  const conversation = useAgents.getState().create({
    provider: "opencode",
    model: modele,
    autonomy: "auto",
    ...(agent === "builder" ? { agent: "builder" } : {}),
  });
  return conversation.id;
}

async function envoyer(id, texte) {
  const { useAgents } = await import("/src/features/agent/store.ts");
  void useAgents.getState().send(id, { text: texte, attachments: [], contexts: [] });
}

/** Répond comme l’utilisateur (emplacement proposé, accord) et dit où en sont toutes les conversations. */
async function suivre(id) {
  const { useAgents } = await import("/src/features/agent/store.ts");
  const etat = useAgents.getState();
  for (const [conversation, vivant] of Object.entries(etat.runtime)) {
    for (const question of vivant.questions) {
      const { title, icon, suggestion } = question.payload;
      const cible =
        suggestion?.kind && suggestion.kind !== "menu"
          ? suggestion
          : {
              color: "steel",
              ...(icon ? { icon } : {}),
              ...suggestion,
              kind: "menu",
              label: suggestion?.label ?? title,
            };
      void etat.answerQuestion(conversation, question.requestId, { title, target: cible });
    }
    for (const accord of vivant.approvals) {
      const choix = accord.options.find((option) => option.kind !== "deny");
      if (choix) void etat.answerApproval(conversation, accord.id, choix.id);
    }
  }
  const tours = etat.loaded[id]?.turns ?? [];
  const dernier = tours.at(-1);
  const occupees = Object.entries(etat.loaded).filter(
    ([conversation, { turns }]) =>
      turns.at(-1)?.status === "running" || (etat.runtime[conversation]?.status ?? "idle") !== "idle",
  );
  return {
    occupe: occupees.length > 0 || Object.values(etat.runtime).some((vivant) => vivant.queued.length > 0),
    etat: dernier?.status,
    erreur: dernier?.error,
    texte: (dernier?.items ?? [])
      .filter((item) => item.kind === "message")
      .map((item) => item.content)
      .join("\n"),
    conversations: Object.keys(etat.loaded).length,
  };
}

const arreter = async () => {
  const { useAgents } = await import("/src/features/agent/store.ts");
  const etat = useAgents.getState();
  await Promise.all(Object.keys(etat.loaded).map((id) => etat.stop(id).catch(() => undefined)));
};

/** Pose le corrigé : des fichiers dans l’espace, puis des commandes `alfred`. */
async function corriger(demande, coeur, service) {
  const fichiers = join(ICI, "corriges", demande.id);
  if (existsSync(fichiers)) cpSync(fichiers, coeur.espace, { recursive: true });
  const commandes = `${fichiers}.json`;
  let entry;
  if (existsSync(commandes))
    for (const { argv, entree } of JSON.parse(readFileSync(commandes, "utf8"))) {
      // `{{adresse}}` et `{{cle}}` : le service de l’essai ; `{{entry}}` : l’entrée du coffre rendue juste avant.
      const rempli = entree?.replace(/\{\{(\w+)\}\}/g, (_, nom) => ({ ...service, entry })[nom]);
      const rendu = await coeur.cli(argv, rempli);
      entry = rendu?.entry ?? entry;
    }
  if (!existsSync(fichiers)) return;
  console.log(JSON.stringify(await coeur.cli(["check"])).slice(0, 700));
  for (const chemin of readdirSync(fichiers, { recursive: true })) {
    const page = /^modules\/([^/]+)\/pages\/([^/]+)\.tsx$/.exec(chemin);
    if (!page) continue;
    const debut = Date.now();
    const rendu = await coeur.cli(["verify", `${page[1]}/${page[2]}`]).catch((error) => ({ report: error.message }));
    console.log(`  verify ${page[1]}/${page[2]} : ${Date.now() - debut} ms, ${rendu.report}`);
  }
}

/** L’agent s’est arrêté pour demander : la demande d’origine disait de ne rien demander, l’utilisateur le confirme. */
const interroge = (texte) =>
  /\?\s*(```\s*)?$|alfred-question|souhaitez-vous|voulez-vous/i.test(texte.trim().slice(-700));

async function essai({ demande, numero, garde, navigateur, relais, modele, binaires }) {
  // Hors du dossier personnel : OpenCode remonte les dossiers parents et chargerait les skills de l’utilisateur.
  const dossier = join(TRAVAIL, options.etiquette, `${demande.id}-${numero}`);
  rmSync(dossier, { recursive: true, force: true });
  mkdirSync(dossier, { recursive: true });
  const requetes = relais.suivre(dossier);
  const guichet = demande.service ? await lancerGuichet() : undefined;
  const depart = demande.depart ? join(ICI, "departs", demande.depart) : undefined;
  const coeur = await lancerCoeur({ dossier, depart, binaires, modele: { ...modele, adresse: relais.adresse } });
  // Construire demande le profil créateur : l’utilisateur du banc l’a choisi dans les Réglages.
  await coeur.invoquer("settings.set", { key: "shell.profile", value: "creator" });
  const onglet = await ouvrirOnglet(navigateur, `http://localhost:14730/?bridge=${coeur.port}`);
  const debut = Date.now();
  const attendu = () => (requetes.attendu ?? 0) + (requetes.enAttente ?? 0);
  let fin = "fini";
  let relances = 0;
  let etat;
  try {
    const texte = typeof demande.texte === "function" ? demande.texte(guichet.service) : demande.texte;
    const id = await onglet.evaluer(preparer, { modele: `banc/${modele.nom}`, agent: demande.agent });
    // `check` lance les tests des fonctions dans l’interface : il attend qu’elle soit ouverte.
    if (options.corriges) await corriger(demande, coeur, guichet?.service);
    if (!options.corriges) await onglet.evaluer(envoyer, id, texte);
    await pause(1500);
    let calme = 0;
    while (!options.corriges) {
      await pause(1000);
      etat = await onglet.evaluer(suivre, id);
      const ecrits = requetes.reduce((somme, requete) => somme + requete.sortie, 0);
      if (ecrits > Number(options.jetons) || Date.now() - debut - attendu() > LIMITE) {
        fin = ecrits > Number(options.jetons) ? "budget de jetons dépassé" : "délai dépassé";
        await onglet.evaluer(arreter);
        break;
      }
      // Une tâche confiée réveille Alfred quand elle finit : on attend un vrai silence.
      calme = etat.occupe ? 0 : calme + 1;
      if (calme < 4) continue;
      if (etat.etat === "error") {
        fin = `erreur du harnais : ${etat.erreur}`;
        break;
      }
      if (!interroge(etat.texte) || relances >= RELANCES) break;
      relances += 1;
      calme = 0;
      await onglet.evaluer(envoyer, id, "Oui, vas-y, continue sans me poser de question et va jusqu’au bout.");
    }
  } catch (error) {
    fin = `banc : ${error.message}`;
  }
  const duree = Date.now() - debut - attendu();
  const juge = await creerJuge({
    coeur,
    onglet,
    espace: coeur.espace,
    depart,
    service: guichet?.service,
    evenements: coeur.evenements,
  });
  try {
    await demande.juger(juge);
  } catch (error) {
    juge.preuve("le juge a pu juger", false, error.message);
  }
  await onglet.capturer(join(dossier, "page.png")).catch(() => undefined);
  const appels = requetes.flatMap((requete) => requete.outils);
  const commandes = appels.map((appel) => appel.arguments);
  const somme = (champ) => requetes.reduce((total, requete) => total + requete[champ], 0);
  const premiereEcriture = requetes.findIndex((requete) =>
    requete.outils.some(
      (appel) =>
        /^(write|edit|apply_patch|patch)$/.test(appel.nom) ||
        /alfred (propose_agent|create_automation|declare_function|declare_client)/.test(appel.arguments),
    ),
  );
  const resultat = {
    demande: demande.id,
    essai: numero,
    reussite: juge.preuves.length > 0 && juge.preuves.every((preuve) => preuve.reussie),
    fin,
    secondes: Math.round(duree / 1000),
    tours: requetes.length,
    relances,
    jetons: {
      depart: requetes[0]?.entree ?? 0,
      avantPremiereEcriture: premiereEcriture < 0 ? null : requetes[premiereEcriture].entree,
      plusGrandContexte: Math.max(0, ...requetes.map((requete) => requete.entree)),
      sortie: somme("sortie"),
    },
    verifications: commandes.filter((commande) => /alfred (check|verify)/.test(commande)).length,
    ecartsAuSocle: [...new Set(ecartsAuSocle(coeur.espace, depart))],
    preuves: juge.preuves,
    reponse: (etat?.texte ?? "").slice(-600),
  };
  writeFileSync(join(dossier, "resultat.json"), JSON.stringify(resultat, null, 2));
  await onglet.fermer();
  await coeur.fermer();
  guichet?.fermer();
  // Les traces restent, l’espace construit aussi ; la maison et les données de l’essai partent.
  rmSync(garde, { recursive: true, force: true });
  for (const nom of [
    "resultat.json",
    "requetes.jsonl",
    "premiere-requete.json",
    "derniere-requete.json",
    "coeur.log",
    "page.png",
  ])
    cpSync(join(dossier, nom), join(garde, nom), {
      force: true,
      errorOnExist: false,
      filter: (source) => existsSync(source),
    });
  cpSync(coeur.espace, join(garde, "espace"), { recursive: true });
  rmSync(dossier, { recursive: true, force: true });
  return resultat;
}

/** Résultats compacts, gardés dans le dépôt : tous les essais de cette étiquette. */
function resumer(racine, modele) {
  const essais = readdirSync(racine)
    .sort()
    .flatMap((nom) => {
      try {
        return [JSON.parse(readFileSync(join(racine, nom, "resultat.json"), "utf8"))];
      } catch {
        return [];
      }
    });
  mkdirSync(join(ICI, "resultats"), { recursive: true });
  writeFileSync(
    join(ICI, "resultats", `${options.etiquette}.json`),
    `${JSON.stringify({ modele: modele.nom, quantification: modele.quantification, source: modele.source, essais }, null, 2)}\n`,
  );
  return essais;
}

const choisies = options.demandes?.split(",");
// `--demandes` donne aussi l’ordre : les plus parlantes d’abord.
const demandes = choisies
  ? choisies.map((id) => DEMANDES.find((demande) => demande.id === id) ?? { inconnue: id })
  : DEMANDES;
const inconnue = demandes.find((demande) => demande.inconnue);
if (inconnue) throw new Error(`Demande inconnue : ${inconnue.inconnue}. ${DEMANDES.map(({ id }) => id).join(", ")}.`);
const binaires = { coeur: join(options.binaires, "coeur"), alfred: join(options.binaires, "alfred") };
const racine = join(CACHE, "essais", options.etiquette);
mkdirSync(racine, { recursive: true });

process.env.BANC_VITE_PORT ??= "14790";
process.env.BANC_VITE_CACHE = join(CACHE, "vite", options.etiquette);
const vite = await createServer({
  root: options.code,
  configFile: join(options.code, "scripts/banc/vite.banc.config.ts"),
  logLevel: "error",
});
await vite.listen();
const portVite = vite.httpServer.address().port;
const navigateur = await lancerNavigateur(join(CACHE, "chrome", options.etiquette), portVite);
const modele = options.corriges
  ? { nom: "corriges", contexte: 8192, fermer: () => undefined }
  : await lancerModele(options.modele);
const relais = await lancerRelais(modele.adresse);
const finir = async () => {
  relais.fermer();
  navigateur.fermer();
  modele.fermer();
  await vite.close();
};
process.on("SIGINT", () => void finir().then(() => process.exit(130)));
process.on("SIGTERM", () => void finir().then(() => process.exit(143)));

const premier = Number(options.premier);
for (let numero = premier; numero < premier + Number(options.essais); numero += 1) {
  for (const demande of demandes) {
    const garde = join(racine, `${demande.id}-${numero}`);
    if (options.reprendre && existsSync(join(garde, "resultat.json"))) continue;
    if (existsSync(ARRET)) break;
    console.log(`▶ ${demande.id} · essai ${numero}`);
    const resultat = await essai({ demande, numero, garde, navigateur, relais, modele, binaires }).catch((error) => {
      console.log(`  banc en panne : ${error.stack}`);
    });
    if (!resultat) continue;
    const ratees = resultat.preuves.filter((preuve) => !preuve.reussie).map((preuve) => preuve.nom);
    console.log(
      `  ${resultat.reussite ? "✓" : "✗"} ${resultat.secondes} s, ${resultat.tours} tours, départ ${resultat.jetons.depart} jetons, ${resultat.fin}${ratees.length ? ` ; manque : ${ratees.join(", ")}` : ""}`,
    );
    resumer(racine, modele);
  }
}
await finir();
process.exit(0);

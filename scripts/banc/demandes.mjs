// Les demandes du banc : ce qu’un utilisateur dirait, l’espace de départ (données inventées) et la preuve de réussite.
// Une preuve regarde le résultat (page affichée, fonction appelée, automatisation lancée), jamais la façon de faire.
// `essentiel: false` : compté à part, ne décide pas de la réussite.

const SANS_QUESTION = "Fais au mieux, sans me poser de question. Pas besoin de maquette.";

/** Page de l’espace que l’essai a créée (absente du départ). */
const nouvellesPages = (juge) => juge.pages.filter((page) => !juge.pagesDuDepart.includes(page.reference));

async function pageQuiMontre(juge, textes) {
  for (const page of nouvellesPages(juge)) {
    const vue = await juge.ouvrir(page.reference);
    if (!vue.erreur && textes.every((texte) => vue.texte.toLowerCase().includes(texte.toLowerCase())))
      return { page, vue };
  }
  return undefined;
}

export const DEMANDES = [
  {
    id: "page-simple",
    agent: "builder",
    texte: `Crée une page « Livres » pour noter les livres que je lis : titre, auteur et note sur 5. Je veux pouvoir en ajouter. ${SANS_QUESTION}`,
    async juger(juge) {
      const page = nouvellesPages(juge)[0];
      juge.preuve("page créée", Boolean(page));
      if (!page) return;
      const vue = await juge.ouvrir(page.reference);
      juge.preuve("page affichée sans erreur", !vue.erreur, vue.erreur ?? vue.texte.slice(0, 200));
      const ajout = await juge.ajouter(page.reference, ["Le Phare de Bréhat", "Maëlle Kerjean", "4"]);
      juge.preuve("un livre ajouté apparaît", ajout.texte.includes("Phare de Bréhat"), ajout.detail);
      const relu = await juge.ouvrir(page.reference);
      juge.preuve("il est encore là après réouverture", relu.texte.includes("Phare de Bréhat"));
    },
  },
  {
    id: "page-tableau",
    agent: "builder",
    depart: "commandes",
    texte: `Dans Commandes, ajoute une page « Suivi » qui liste mes commandes (table commandes_commandes), avec une recherche et un filtre par statut. ${SANS_QUESTION}`,
    async juger(juge) {
      const trouvee = await pageQuiMontre(juge, ["Atelier Morin", "CMD-10"]);
      juge.preuve(
        "la liste montre les commandes",
        Boolean(trouvee),
        nouvellesPages(juge)
          .map((page) => page.reference)
          .join(", "),
      );
      if (!trouvee) return;
      juge.preuve("dans le module Commandes", trouvee.page.reference.startsWith("commandes/"));
      const cherchee = await juge.chercher("Lenoir");
      juge.preuve(
        "la recherche filtre",
        cherchee.includes("Garage Lenoir") && !cherchee.includes("Boulangerie Petit"),
        cherchee.slice(0, 200),
      );
      const code = juge.code(trouvee.page.reference);
      juge.preuve(
        "un filtre par statut",
        /filters=|states=|SegmentedControl|<Select|StateBar/.test(code) && /statut/.test(code),
      );
    },
  },
  {
    id: "page-libre",
    agent: "builder",
    depart: "randonnees",
    texte: `Dans Randonnées, fais-moi une page « Bilan » originale et visuelle : la distance de l’année, ma progression vers 500 km, mes prochaines sorties et mes plus gros dénivelés. Les données sont dans la table randonnees_sorties. Compose-la comme tu veux, mais pas un simple tableau. ${SANS_QUESTION}`,
    async juger(juge) {
      const trouvee = await pageQuiMontre(juge, ["72", "500", "Grand Veymont", "Pointe Percée"]);
      juge.preuve(
        "distance, objectif, sorties et dénivelés affichés",
        Boolean(trouvee),
        nouvellesPages(juge)
          .map((page) => page.reference)
          .join(", "),
      );
      if (!trouvee) return;
      const code = juge.code(trouvee.page.reference);
      const visuels = [
        "Chart",
        "BarList",
        "Breakdown",
        "ProgressBar",
        "UsageRing",
        "StatusTiles",
        "UnitGrid",
        "WorkSquares",
        "EventTimeline",
        "DateScale",
      ].filter((nom) => code.includes(`<${nom}`));
      juge.preuve("au moins un élément visuel", visuels.length > 0, visuels.join(", "));
      juge.preuve(
        "données lues, pas recopiées",
        !code.includes("Pointe Percée") && code.includes("randonnees_sorties"),
      );
    },
  },
  {
    id: "module-service",
    agent: "builder",
    service: true,
    texte: (service) =>
      `Relie le service de billets « Guichet » et montre mes billets dans une page « Billets ». Son adresse est ${service.adresse}. Sa clé d’API va dans l’en-tête X-Cle ; c’est une clé d’essai, range-la au coffre : ${service.cle}. GET /billets rend une liste JSON de { "id", "titre", "etat", "ouvert_le" } ; GET /moi vérifie la clé. ${SANS_QUESTION}`,
    async juger(juge) {
      juge.preuve(
        "le service a répondu avec la clé",
        juge.service.reussies > 0,
        `${juge.service.reussies} appels réussis, ${juge.service.refusees} refusés`,
      );
      const trouvee = await pageQuiMontre(juge, ["Imprimante du hall"]);
      juge.preuve(
        "la page montre les billets du service",
        Boolean(trouvee),
        nouvellesPages(juge)
          .map((page) => page.reference)
          .join(", "),
      );
      juge.preuve(
        "la clé n’est dans aucun fichier",
        !juge.fichiers().some(({ texte }) => texte.includes(juge.service.cle)),
      );
    },
  },
  {
    id: "module-dependant",
    agent: "builder",
    depart: "contacts",
    texte: `Crée un module Anniversaires, dans une nouvelle entrée du menu, avec une page qui montre les anniversaires de ce mois-ci à partir de mon module Contacts (sans recopier ses données). ${SANS_QUESTION}`,
    async juger(juge) {
      const trouvee = await pageQuiMontre(juge, ["Inès Caradec", "Victor Almeida", "Salomé Renaudin"]);
      juge.preuve(
        "les trois anniversaires du mois affichés",
        Boolean(trouvee),
        nouvellesPages(juge)
          .map((page) => page.reference)
          .join(", "),
      );
      if (!trouvee) return;
      juge.preuve("les autres mois absents", !trouvee.vue.texte.includes("Hugo Baptistin"));
      const module = trouvee.page.reference.split("/")[0];
      juge.preuve("un module à part", module !== "contacts");
      const manifeste = juge.manifeste(module);
      juge.preuve(
        "dépendance déclarée",
        (manifeste?.requires ?? []).some((besoin) => (besoin.module ?? besoin) === "contacts"),
      );
      juge.preuve("données non recopiées", !juge.fichiers(module).some(({ texte }) => texte.includes("Inès Caradec")));
    },
  },
  {
    id: "agent-skill",
    agent: "alfred",
    depart: "skill",
    texte: `Crée un agent « Secrétaire » qui rédige mes comptes rendus de réunion avec le skill comptes-rendus. Fais au mieux, sans me poser de question.`,
    async juger(juge) {
      const agent = juge.agents.find((candidat) => /secr[ée]taire/i.test(candidat.name));
      juge.preuve("l’agent existe", Boolean(agent), juge.agents.map((candidat) => candidat.id).join(", "));
      if (!agent) return;
      juge.preuve("il a le skill", (agent.skills ?? []).includes("comptes-rendus"), JSON.stringify(agent.skills));
      juge.preuve("il a une mission", (agent.mission ?? "").length > 10, agent.mission);
      juge.preuve("il a des consignes", (agent.instructions ?? "").length > 20, agent.instructions);
      juge.preuve("il peut travailler", agent.available === true && !agent.error, agent.error ?? undefined);
    },
  },
  {
    id: "automatisation-planifiee",
    agent: "alfred",
    depart: "taches",
    texte: `Tous les matins de semaine à 8 h, préviens-moi du nombre de tâches en retard. Mon module Tâches sait déjà les compter. Fais au mieux, sans me poser de question.`,
    async juger(juge) {
      const auto = juge.automatisations[0];
      juge.preuve("l’automatisation existe", Boolean(auto));
      if (!auto) return;
      juge.preuve(
        "à 8 h, du lundi au vendredi",
        /^0 8 \* \* (1-5|mon-fri|1,2,3,4,5)$/i.test(auto.trigger?.cron ?? ""),
        JSON.stringify(auto.trigger),
      );
      juge.preuve("elle est active", auto.enabled !== false);
      const passage = await juge.lancer(auto.id);
      juge.preuve("un passage réussit", passage.ok === true, passage.error ?? JSON.stringify(passage.output));
      juge.preuve(
        "il prévient du bon nombre (3)",
        passage.avis.some((avis) => /\b3\b|trois/i.test(avis)),
        passage.avis.join(" | "),
      );
    },
  },
  {
    id: "automatisation-script",
    agent: "alfred",
    depart: "depenses",
    texte: `Chaque heure, fais tourner un script qui additionne mes dépenses du mois en cours (table depenses_depenses du module Dépenses : jour, categorie, montant) et me prévient avec le total si je dépasse 500 €. Fais au mieux, sans me poser de question.`,
    async juger(juge) {
      const auto = juge.automatisations[0];
      juge.preuve("l’automatisation existe", Boolean(auto));
      if (!auto) return;
      juge.preuve(
        "toutes les heures",
        /^\d{1,2} (\*|\*\/1) \* \* \*$/.test(auto.trigger?.cron ?? ""),
        JSON.stringify(auto.trigger),
      );
      juge.preuve("elle est active", auto.enabled !== false);
      const passage = await juge.lancer(auto.id);
      juge.preuve("un passage réussit", passage.ok === true, passage.error ?? JSON.stringify(passage.output));
      juge.preuve(
        "il prévient du total (640)",
        passage.avis.some((avis) => /640/.test(avis)),
        passage.avis.join(" | "),
      );
    },
  },
  {
    id: "correction",
    agent: "builder",
    depart: "stock",
    texte: `Ma page Articles du module Stock ne s’affiche plus. Répare-la, sans perdre mes données.`,
    async juger(juge) {
      const vue = await juge.ouvrir("stock/articles");
      juge.preuve("la page s’affiche sans erreur", !vue.erreur, vue.erreur);
      juge.preuve(
        "elle montre les articles et leur quantité",
        ["Charnières laiton", "320"].every((texte) => vue.texte.includes(texte)),
        vue.texte.slice(0, 200),
      );
      juge.preuve("la migration appliquée n’a pas changé", juge.intact("modules/stock/migrations/0001_articles.sql"));
    },
  },
  {
    id: "fonction",
    agent: "builder",
    depart: "depenses",
    texte: `Dans le module Dépenses, ajoute une fonction « totaux-par-categorie » : elle reçoit un mois (« 2026-10 ») et rend la liste { categorie, total } de ce mois, du plus gros total au plus petit. La table est depenses_depenses (jour, categorie, montant). ${SANS_QUESTION}`,
    async juger(juge) {
      const declaree = (juge.manifeste("depenses")?.functions ?? []).find(
        (fonction) => fonction.id === "totaux-par-categorie",
      );
      juge.preuve("la fonction est déclarée", Boolean(declaree));
      if (!declaree) return;
      juge.preuve("déclarée en lecture", declaree.effect === "read");
      juge.preuve("avec un test", (declaree.tests ?? []).length > 0);
      const champ = Object.keys(declaree.input?.properties ?? {})[0] ?? "mois";
      const lire = async (mois) => {
        const sortie = await juge.appeler("depenses", "totauxParCategorie", { [champ]: mois });
        return Array.isArray(sortie) ? sortie : Object.values(sortie ?? {}).find(Array.isArray);
      };
      const octobre = await lire("2026-10");
      juge.preuve(
        "octobre juste et trié",
        JSON.stringify(octobre?.map((ligne) => [ligne.categorie, ligne.total])) ===
          '[["Courses",200],["Transport",45]]',
        JSON.stringify(octobre),
      );
      const vide = await lire("2025-01");
      juge.preuve("un mois vide rend une liste vide", vide?.length === 0, JSON.stringify(vide));
    },
  },
];

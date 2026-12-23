/**
 * Rubriques des Réglages : noms des groupes, des rubriques et de leurs onglets, et les textes de « Premiers pas ».
 * Une rubrique = un sujet ; le détail technique va sous « Avancé ».
 */
const plural = (count: number, one: string, many: string) => (count > 1 ? many : one);

export const rubrics = {
  groups: {
    you: "Vous",
    alfred: "Alfred",
    space: "Cet espace",
    computer: "Ordinateur",
  },
  labels: {
    start: "Premiers pas",
    appearance: "Apparence",
    menu: "Menu",
    voice: "Voix",
    shortcuts: "Raccourcis",
    agents: "Agents",
    models: "Modèles",
    memory: "Mémoire",
    automations: "Automatisations",
    modules: "Modules",
    skills: "Skills",
    accounts: "Comptes",
    access: "Accès",
    backups: "Sauvegardes",
    spaces: "Espaces",
    system: "Système",
    workshop: "Atelier",
    profile: "Profil créateur",
  },
  tabs: {
    answer: "Répondre",
    senses: "Voir, entendre, chercher",
    installed: "Installés",
    discover: "Découvrir",
  },
  /** Nom de la flèche qui quitte les Réglages. */
  back: "Revenir à Alfred",
  /** Recherche sans résultat : le texte tapé part à Alfred. */
  ask: "Demander à Alfred",
  askFailed: "Question non envoyée",
  /** Pages qu’un module place dans les Réglages : elles s’ouvrent depuis la page de ce module. */
  modulePages: "Pages de ce module",
  openPage: "Ouvrir",
  start: {
    waiting: "Ce qui attend un geste",
    readFailed: "Les modules n’ont pas pu être lus",
    loading: "Lecture de l’état d’Alfred",
    space: "Choisir votre espace de travail",
    spaceDone: (name: string) => `« ${name} » est ouvert. Il garde vos modules, vos pages et votre historique.`,
    spaceTodo: "Un espace de travail est un dossier qui garde vos modules et vos pages.",
    spaceAction: "Voir les espaces",
    agent: "Brancher un agent",
    agentTodo: "Installez Claude Code, Codex ou OpenCode : l’agent répond dans la page Agent.",
    agentDone: (names: string, count: number) => `${names} ${plural(count, "répond", "répondent")} dans la page Agent.`,
    agentAction: "Voir l’agent",
    ai: "Choisir où tourne l’IA",
    aiTodo: "Sur cet ordinateur, privé et gratuit, ou par un service en ligne, plus puissant.",
    aiDoneLocal: "L’IA tourne sur cet ordinateur.",
    aiDoneOnline: (host: string) => `L’IA passe par ${host}.`,
    aiAction: "Voir les modèles",
    module: "Installer un premier module",
    moduleTodo: "Un module ajoute des pages et des fonctions : un suivi de tâches, vos notes, vos réunions.",
    moduleDone: (count: number) =>
      `${count} ${plural(count, "module installé", "modules installés")} dans cet espace de travail.`,
    moduleAction: "Parcourir les modules",
    accounts: "Tester vos comptes",
    accountsTodo: (count: number) =>
      `${count} ${plural(count, "compte n’est pas encore prêt", "comptes ne sont pas encore prêts")}. Alfred teste un compte avant de s’en servir.`,
    accountsDone: "Tous vos comptes sont testés et prêts.",
    accountsAction: "Voir les comptes",
    backups: "Mettre vos sauvegardes à l’abri",
    backupsTodo:
      "Alfred copie vos données chaque jour sur cet ordinateur. Ajoutez une copie sur un disque externe ou un dossier synchronisé.",
    backupsDone: (folder: string) => `Une copie de vos données va aussi dans « ${folder} ».`,
    backupsAction: "Choisir un dossier…",
    unreadable: (detail: string) => `Cet état n’a pas pu être lu : ${detail}`,
  },
  spaces: {
    yours: "Vos espaces",
    leave: "Quitter cet espace",
    welcome: "Revoir l’accueil",
    welcomeDescription: "La présentation du premier lancement, pour la montrer à quelqu’un.",
    closeNamed: (name: string) => `Fermer « ${name} »`,
  },
  backups: {
    setting: "Réglage",
    list: (name: string) => `Sauvegardes de l’espace « ${name} »`,
    toDo: "À faire",
    none: "Aucune sauvegarde pour l’instant",
    copyIn: (folder: string) => `Une copie va aussi dans « ${folder} ».`,
    copyNone: "Aucun dossier choisi. Un disque externe ou un dossier synchronisé vous protège d’une panne.",
  },
  transfer: {
    title: "Données d’un module",
    export: "Exporter les données d’un module",
    exportDescription: "Un fichier avec ses tables et ses fichiers, pour un autre ordinateur ou un autre espace.",
    import: "Importer des données",
    importDescription: "Remplace les données d’un module par celles d’un fichier exporté.",
    none: "Aucun module dans cet espace de travail.",
  },
  ai: {
    place: "Place sur l’ordinateur",
  },
  background: {
    keepOnClose: "Garder Alfred en arrière-plan quand je ferme la fenêtre",
    keepOnCloseDescription:
      "La fenêtre se cache et Alfred continue de travailler. Son icône, près de l’horloge, la rouvre ; « Quitter Alfred » l’arrête.",
    launchAtLogin: "Ouvrir Alfred à l’ouverture de session",
    launchAtLoginDescription: "Alfred démarre caché : seule son icône apparaît, près de l’horloge.",
    notRead: "Réglages de l’arrière-plan non lus",
    loginNotRead: "Démarrage avec la session non lu",
  },
  diagnostic: {
    monitor: "Moniteur de performance",
    monitorDescription: "Mesure ce qui ralentit l’affichage. Il s’ouvre aussi par Ctrl+K.",
    open: "Ouvrir",
  },
  modules: {
    waiting: "À voir",
    installed: "Installés",
    discover: "À découvrir dans vos marketplaces",
    discoverEmpty: "Vos marketplaces ne proposent pas d’autre module.",
    installedEmpty: "Aucun module installé depuis un marketplace.",
    describe: (version: string, marketplace: string) =>
      [version ? `version ${version}` : "", marketplace ? `marketplace ${marketplace}` : ""]
        .filter(Boolean)
        .join(" · "),
    stepsLeft: (left: number) => `${left} ${plural(left, "étape à finir", "étapes à finir")}`,
    resume: "Reprendre le réglage",
    settings: "Réglages du module",
    details: (name: string) => `Voir la fiche de ${name}`,
  },
};

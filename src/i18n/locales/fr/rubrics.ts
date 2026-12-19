/**
 * Rubriques des Réglages (socle-ui 3.11, îlots) : noms des groupes et des rubriques, phrase d’intro, état, et les
 * textes de « Bien démarrer ». Une rubrique = un sujet ; le détail technique va sous « Avancé ».
 */
const plural = (count: number, one: string, many: string) => (count > 1 ? many : one);

export const rubrics = {
  groups: {
    you: "Vous",
    space: "Cet espace de travail",
    assistant: "Assistant",
    extensions: "Extensions",
    advanced: "Avancé",
  },
  labels: {
    start: "Bien démarrer",
    appearance: "Apparence",
    menu: "Menu de gauche",
    shortcuts: "Raccourcis",
    voice: "Voix et dictée",
    background: "Arrière-plan",
    spaces: "Espaces de travail",
    backups: "Sauvegardes",
    transfer: "Exporter et importer",
    activity: "Activité",
    agents: "Agent",
    conversations: "Conversations",
    aiModels: "Modèles d’IA",
    memory: "Mémoire",
    access: "Accès et confidentialité",
    modules: "Modules",
    marketplaces: "Marketplaces",
    skills: "Skills",
    accounts: "Comptes et clés",
    history: "Historique des réglages",
    modelSource: "Source des modèles",
    textEditor: "Éditeur de texte",
    themes: "Thèmes personnels",
    profile: "Profil créateur",
    diagnostic: "Diagnostic",
  },
  intros: {
    start: "Quelques étapes pour qu’Alfred travaille pour vous. Chacune se reprend plus tard.",
    appearance: "La langue, les couleurs et la taille du texte. Tout s’applique tout de suite.",
    menu: "Ce que montre le menu de gauche, et dans quel ordre.",
    shortcuts: "Les touches qui ouvrent ce dont vous vous servez souvent.",
    voice: "Parler à Alfred au lieu de taper, et l’écouter vous répondre.",
    background: "Alfred peut rester ouvert sans sa fenêtre : vos automatisations et vos conversations continuent.",
    spaces:
      "Chaque espace de travail est un dossier. Il garde ses modules, ses pages et son historique. Passez de l’un à l’autre quand vous voulez.",
    backups: "Alfred copie les données de vos modules chaque jour, et avant chaque changement important d’un module.",
    transfer: "Emportez les données d’un module dans un fichier, ou reprenez-les depuis un fichier.",
    activity: "Ce qui tourne pour vous, et ce qui demande un geste.",
    agents: "L’agent qui travaille pour vous, son modèle et ce qu’il fait sans vous demander.",
    conversations: "Les modèles qui titrent vos conversations et écrivent vos pages, et vos conversations rangées.",
    aiModels:
      "Alfred se sert de modèles d’IA pour chercher, lire les images, écouter et parler. Choisissez où ils tournent.",
    memory: "Ce qu’Alfred retient de vos échanges, et ce qu’il oublie.",
    access: "Ce que vos modules ont le droit de faire, les dossiers qu’ils lisent et les modèles réservés.",
    modules:
      "Les modules ajoutent des pages et des fonctions à cet espace de travail. Installez-les d’un clic ; Alfred vous guide ensuite pour les régler.",
    marketplaces: "Les catalogues où vous trouvez des modules et des skills.",
    skills: "Les savoir-faire que vos agents et vos modules utilisent.",
    accounts: "Les comptes et les clés dont vos modules se servent. Alfred les teste avant de s’en servir.",
    history: "Les versions des réglages de cet espace de travail, enregistrées dans son historique.",
    modelSource: "D’où Alfred télécharge les modèles d’IA qui tournent sur cet ordinateur.",
    textEditor: "L’éditeur qui ouvre un dossier quand vous le demandez à Alfred.",
    themes: "Vos propres thèmes de couleurs, gardés dans un dossier de cet ordinateur.",
    profile: "Ce que vous voyez dans Alfred : ses pages seules, ou aussi de quoi créer des modules.",
    diagnostic: "Des outils pour comprendre un ralentissement.",
  },
  status: {
    spaceOpen: (name: string) => `« ${name} » est ouvert`,
    noSpace: "Aucun espace de travail ouvert",
    backedUpHere: (when: string) => `Dernière sauvegarde : ${when}, sur cet ordinateur seulement`,
    backedUpTwice: (when: string) => `Dernière sauvegarde : ${when}, avec une copie dans un autre dossier`,
    noBackup: "Aucune sauvegarde pour l’instant",
    aiReady: (ready: number, total: number) =>
      `${ready} ${plural(ready, "fonction prête", "fonctions prêtes")} sur ${total}`,
    modules: (installed: number, waiting: number) =>
      waiting > 0
        ? `${installed} ${plural(installed, "module installé", "modules installés")}, ${waiting} ${plural(waiting, "demande", "demandent")} un geste`
        : `${installed} ${plural(installed, "module installé", "modules installés")}, tout est prêt`,
    noModule: "Aucun module installé",
  },
  start: {
    waiting: "Ce qui attend un geste",
    waitingEmpty: "Rien n’attend un geste.",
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

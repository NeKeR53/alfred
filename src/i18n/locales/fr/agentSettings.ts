/** Libellés de la rubrique `agentSettings`, en français : la référence des autres langues (`../<langue>/agentSettings.ts`). */
const plural = (count: number, one: string, many: string) => (count > 1 ? many : one);

export const agentSettings = {
  autonomyLevels: {
    ask: {
      label: "Demander hors de ses dossiers",
      description:
        "L’agent lit et écrit sans demander dans le dossier de l’espace de travail et dans le dossier de travail. Il vous présente une carte d’accord pour lancer une commande, écrire ailleurs ou accéder au réseau. Les fonctions de vos modules, envois compris, partent sans carte.",
    },
    auto: {
      label: "Ne jamais demander",
      description: "L’agent ne demande jamais : commandes, écritures et réseau, partout où il en a le droit.",
    },
    strict: {
      label: "Toujours demander",
      description:
        "L’agent demande votre accord avant chaque écriture et chaque commande, même dans l’espace de travail.",
    },
  },
  /** Une fenêtre sans aucun modèle coché. */
  keepOneModel: "Gardez au moins un modèle",
  readsSecrets: "Peut lire les données secrètes",
  readsSecretsWith: (names: string) => `Peut lire les données secrètes : ${names}`,
  answers: "Pour vous répondre",
  titles: "Pour donner un titre",
  forModules: "Pour vos modules",
  /** Ce qu’un agent fait sans demander. */
  rights: {
    title: "Un nouvel agent est",
    description: "Alfred aussi, et chaque agent qui suit Alfred.",
    strict: "Il demande tout",
    ask: "Libre dans ses dossiers",
    auto: "Libre partout",
  },
  pause: "Il repart à neuf, avec sa mémoire, après une pause de",
  hours: (count: number) => `${count} h`,
  editor: {
    missingCommand: "Saisissez la commande de lancement de l’éditeur.",
    missingPlaceholder: (placeholder: string) => `Ajoutez ${placeholder} pour transmettre le dossier à l’éditeur.`,
    unclosedQuote: "Fermez les guillemets de la commande de l’éditeur.",
    title: "Éditeur de texte",
    description: "Ouvre le dossier de travail d’une conversation depuis la barre de la page Agent.",
    enable: "Activer l’éditeur de texte",
    command: "Commande de lancement",
    commandDescription: (placeholder: string) =>
      `Insérez ${placeholder} à l’endroit où le dossier doit être transmis. Les guillemets sont nécessaires si le chemin contient des espaces.`,
  },
  model: {
    notSecret: "Pas un modèle secret : estampillez-le dans Réglages › Modèles.",
    notInstalled: (label: string) => `${label} (non installé)`,
    default: "Modèle par défaut",
    list: "Liste des modèles",
    label: "Modèle",
    listUnavailable: (error: string) =>
      `Liste des modèles indisponible : ${error} Vérifiez que le harnais est installé et connecté.`,
  },
  effort: { label: "Raisonnement", default: "Raisonnement par défaut" },
  shownModels: {
    title: (provider: string) => `Modèles ${provider}`,
    description: (shown: number, total: number) =>
      `${shown} ${plural(shown, "affiché", "affichés")} sur ${total}. Un modèle masqué reste utilisable s’il est déjà choisi.`,
    search: (provider: string) => `les modèles ${provider}`,
    defaultReasoning: "raisonnement par défaut",
    emptyTitle: "Aucun modèle trouvé",
    emptyDescription: "Modifiez votre recherche.",
    showAll: "Tout afficher",
    hideAll: "Tout masquer",
  },
  shownCount: (shown: number, total: number) => `${shown} modèles affichés sur ${total}`,
  chooseShownOf: (provider: string) => `Choisir les modèles affichés de ${provider}`,
  harnesses: "Harnais",
  checkAgain: "Vérifier de nouveau les harnais",
  notSaved: "Le réglage des agents n’a pas été enregistré",
  sameAsConversations: "Comme les conversations",
  archived: {
    resume: "Reprendre",
    title: "Conversations archivées",
    actionFailed: "L’action a échoué.",
    restored: "Conversation restaurée",
    restoredDescription: (title: string) => `${title} est de nouveau dans la page Agent.`,
    deleteTitle: (title: string) => `Supprimer définitivement « ${title} » ?`,
    deleteMessage:
      "Son relevé et ses fichiers d’échange sont effacés et ne pourront pas être restaurés. Ce que l’agent a créé dans l’espace de travail reste en place.",
    deleteConfirm: "Supprimer définitivement",
    deleted: "Conversation supprimée",
    deletedAll: "Conversations supprimées",
    deletedCount: (count: number) =>
      `${count} ${plural(count, "conversation", "conversations")} ${plural(count, "effacée", "effacées")}.`,
    deleteAll: "Tout supprimer",
    deleteAllTitle: (count: number) => `Supprimer les ${count} conversations archivées ?`,
    deleteAllMessage:
      "Leurs relevés et leurs fichiers d’échange sont effacés et ne pourront pas être restaurés. Ce que les agents ont créé dans l’espace de travail reste en place.",
  },
};

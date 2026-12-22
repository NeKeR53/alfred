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
  sessions: {
    title: "Sessions des agents",
    description:
      "Chaque agent garde un seul fil avec vous. Derrière ce fil, il repart d’une session neuve quand le dernier échange est ancien, avec ses résumés et sa mémoire.",
    after: "Nouvelle session après",
    afterDescription: "Temps sans échange au-delà duquel l’agent ne reprend pas l’ancienne session.",
    hours: (count: number) => `${count} h`,
    byDefault: (label: string) => `${label} (par défaut)`,
  },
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
  harness: {
    checking: "Vérification…",
    unknown: "État inconnu",
    checkFailed: (label: string, error: string) => `L’état de ${label} n’a pas pu être vérifié : ${error}`,
    notInstalled: "Non installé",
    notInstalledDescription: (label: string) =>
      `Pas trouvé sur cet ordinateur. Installez ${label}, puis connectez-vous dans un terminal ; Alfred le détecte à la prochaine vérification.`,
    notLoggedIn: "Non connecté",
    notLoggedInDescription: (label: string) =>
      `Connectez-vous à ${label} dans un terminal pour qu’Alfred puisse l’utiliser.`,
    loggedIn: "Connecté",
    installed: "Installé",
  },
  model: {
    notSecret: "Pas un modèle secret : estampillez-le dans Réglages → Modèles d’IA.",
    notInstalled: (label: string) => `${label} (non installé)`,
    default: "Modèle par défaut",
    list: "Liste des modèles",
    label: "Modèle",
    chooseShown: "Choisir les modèles affichés…",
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
  harnessesDescription:
    "Les programmes qui font tourner vos agents : Claude Code, Codex, OpenCode. Installation et connexion se font dans un terminal.",
  checkAgain: "Vérifier de nouveau les harnais",
  noAgentTitle: "Aucun harnais installé",
  noAgentDescription:
    "Installez Claude Code, Codex ou OpenCode sur ce poste, puis connectez-vous-y dans un terminal. Vérifiez ensuite de nouveau : le harnais apparaîtra ici et dans le menu.",
  notSaved: "Le réglage des agents n’a pas été enregistré",
  defaults: "Par défaut",
  defaultsDescription: "Le modèle et le raisonnement de départ. Chaque conversation peut les changer.",
  conversations: "Conversations",
  conversationsDescription: "Le harnais et le modèle qui répondent quand vous ouvrez une conversation.",
  titling: "Titre des conversations",
  titlingDescription: "Le modèle qui donne un titre à chaque conversation.",
  pageModel: "Pages et fonctions",
  pageModelDescription: "Pour résumer, classer ou rédiger depuis vos pages et vos fonctions.",
  sameAsConversations: "Comme les conversations",
  autonomy: "Autonomie",
  autonomyDefault: "Autonomie par défaut",
  autonomyDescription: "Ce que l’agent peut faire sans vous demander. Chaque conversation peut la changer.",
  archived: {
    title: "Conversations archivées",
    titleWithCount: (count: number) => `Conversations archivées · ${count}`,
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
    description: "Masquées de la page Agent, sans rien effacer. Les désarchiver les remet dans la liste.",
    deleteAll: "Tout supprimer",
    deleteAllTitle: (count: number) => `Supprimer les ${count} conversations archivées ?`,
    deleteAllMessage:
      "Leurs relevés et leurs fichiers d’échange sont effacés et ne pourront pas être restaurés. Ce que les agents ont créé dans l’espace de travail reste en place.",
    empty: "Aucune conversation archivée. Archivez une conversation depuis la page Agent.",
    subtitle: (provider: string, date: string) => `${provider} · archivée le ${date}`,
    unarchive: (title: string) => `Désarchiver ${title}`,
    deleteOne: (title: string) => `Supprimer définitivement ${title}`,
  },
};

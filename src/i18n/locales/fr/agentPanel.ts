const plural = (count: number, one: string, many: string) => (count > 1 ? many : one);

/** Panneau de droite d’un agent (AP-108) : ses sections, dans l’ordre du panneau. */
export const agentPanel = {
  failed: "Échec",
  paused: "En pause",
  /** Une lecture en panne ; la raison est dessous. */
  notRead: {
    work: "Travaux non lus",
    questions: "Questions non lues",
    automations: "Automatisations non lues",
    exchanges: "Échanges non lus",
  },
  states: { waiting: "Vous attend", working: "Au travail", idle: "Disponible" },
  identity: {
    defaultModel: "Modèle par défaut",
    sandboxActive: "Bac à sable actif",
    sandboxOpen: "Accès complet",
    sandboxLimited: {
      claudeOutsideWorkspace: "Sans bac à sable hors de son dossier",
      codexWindowsAsk: "Sans bac à sable sous Windows",
      codexFullAuto: "Sans bac à sable en autonomie totale",
    },
  },
  now: {
    questionGone: "Question non affichée",
    see: "Voir",
    notStopped: "Activité non arrêtée",
  },
  /** Fiche, réglée sur place : noms de ses blocs, et ce qui s’y fait. */
  card: {
    automations: "Automatisations",
    tools: "Modules et skills",
    addTool: "Ajouter un module ou un skill",
    remove: "Retirer",
    access: "Accès et modèle",
    rules: "Règles",
    all: "Tous ses réglages",
    notSaved: "Réglage non enregistré",
    timeNotSaved: "Heure non enregistrée",
  },
  exchanges: {
    title: "Échanges passés",
    kinds: {
      missionReceived: (peer: string) => `Mission de ${peer}`,
      missionConfided: (peer: string) => `Mission confiée à ${peer}`,
      missionRequested: (peer: string) => `Mission demandée pour ${peer}`,
      missionRequestedFor: (peer: string) => `Mission demandée par ${peer}`,
      missionRequestReceived: (peer: string) => `Demande de ${peer}`,
      question: (peer: string, out: boolean) => (out ? `Question à ${peer}` : `Question de ${peer}`),
      information: (peer: string, out: boolean) => (out ? `Information à ${peer}` : `Information de ${peer}`),
      answer: (peer: string, out: boolean) => (out ? `Réponse à ${peer}` : `Réponse de ${peer}`),
    },
    statuses: {
      running: "En cours",
      waiting: "En attente",
      done: "Terminée",
      failed: "Échec",
      declined: "Refusée",
      accepted: "Confiée",
      pending: "À décider",
    },
  },
  memory: {
    title: "Mémoire",
    open: "Ouvrir le carnet",
    modalTitle: (name: string) => `Carnet de ${name}`,
    modalDescription: "Lecture seule : l’agent écrit seul dans son carnet.",
    note: "Note",
    reading: "Lecture du carnet…",
    notRead: "Carnet non lu",
    empty: "Le carnet est vide.",
  },
  session: {
    title: "Session",
    fillText: (turns: number, percent: number) => `${turns} ${plural(turns, "tour", "tours")} · pleine à ${percent} %`,
    pending: "Session neuve au prochain message",
    freshStart: "Repartir à neuf",
    freshReason: "Demandé par l’utilisateur",
    freshDone: "La prochaine demande part dans une session neuve",
    freshDoneDescription: "Le fil reste entier ; l’agent reçoit ses résumés et sa mémoire.",
    nearlyFull: "Session presque pleine",
  },
};

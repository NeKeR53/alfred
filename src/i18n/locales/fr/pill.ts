/** Libellés de la pastille d’Alfred (AP-2 à AP-5), en français : la référence des autres langues (`../<langue>/pill.ts`). */
export const pill = {
  name: "Alfred",
  idle: "Je vous écoute dès que vous parlez",
  listening: "Je vous écoute…",
  typingPlaceholder: "Demandez à Alfred…",
  typingLabel: "Message pour Alfred",
  changePlaceholder: "Que faut-il changer ?",
  /** Pour nommer une voix de la réunion (AP-114). */
  namePlaceholder: "Son nom",
  thinking: "Alfred réfléchit…",
  done: "C’est noté",
  failed: "Je n’ai pas pu finir",
  report: "Le travail est fini",
  later: "Plus tard",
  other: "Autre chose",
  /** « Mails s’en occupe ». */
  handles: "s’en occupe",
  entrusted: "C’est confié",
  /** « Mails n’a pas pu finir ». */
  failedWork: "n’a pas pu finir",
  waiting: (count: number) => (count > 1 ? `${count} autres questions attendent` : "1 autre question attend"),
  open: "Ouvrir",
  close: "Fermer",
  send: "Envoyer",
  write: "Écrire",
  work: {
    step: (position: number, total: number) => `Étape ${position} sur ${total}`,
    works: (agent: string) => `${agent} travaille`,
  },
  /** À la suite du nom de l’agent : « Mails travaille ». */
  agents: {
    works: "travaille",
    failed: "n’a pas pu finir",
    tasks: (count: number) => `mène ${count} tâches`,
    working: (names: string) => `${names} travaillent`,
  },
  muted: {
    call: "Je me tais : un appel est en cours",
    mic: "Je me tais : une autre app utilise le micro",
    sound: "Je me tais : du son sort des haut-parleurs",
    quiet: "Je ne parle que si vous me parlez : « Ne pas déranger » est actif",
  },
  approval: {
    allow: "Autoriser",
    allowAlways: "Toujours ici",
    deny: "Refuser",
    see: "Voir",
  },
  preview: {
    sources: "Repris de la mémoire",
    rest: "Signature et mentions",
    original: "Message d’origine",
    details: "Détails",
    file: {
      openWith: "Ouvrir avec l’application",
      reveal: "Montrer dans le dossier",
      copy: "Copier le fichier",
      /** Une présentation que ce poste ne sait pas convertir. */
      rough: "Aperçu simplifié, sans les graphiques",
    },
  },
  live: {
    listening: "Je vous écoute. Dites « c’est bon » pour finir.",
    end: "Terminer",
  },
  meeting: {
    context: "Question en réunion",
    searching: "Je cherche…",
    say: "Dire",
    cancel: "Annuler",
    speaking: "Alfred parle dans la réunion…",
    done: "C’est dit dans la réunion",
    failed: "Alfred n’a rien à proposer",
  },
  activities: {
    stop: "Arrêter",
    stopFailed: "L’activité n’a pas pu être arrêtée.",
  },
  shortcuts: {
    title: "Partout sur l’ordinateur",
    hint: "Même quand Alfred est caché. Pour dicter, tenez la touche et parlez, puis relâchez. Ou appuyez une fois pour commencer, une fois pour envoyer. Échap annule.",
    notRead: "Les raccourcis de la pastille n’ont pas pu être lus",
    notActive: (label: string) => `Le raccourci « ${label} » n’est pas actif`,
    actions: {
      pill: "Dicter à Alfred",
      dictate: "Dicter, autre touche",
      write: "Écrire à Alfred",
      live: "Parler en continu",
      bar: "Voir les agents",
      meeting: "Répondre en réunion",
    },
  },
  settings: {
    live: "Conversation à la voix",
    liveDescription:
      "Appuyez sur le raccourci « Parler en continu », ou choisissez-le dans le menu de l’icône : parlez, Alfred répond à voix haute puis vous réécoute. « C’est bon », Échap ou le raccourci finissent.",
    liveIdle: "Elle s’arrête si personne ne parle",
    liveBargeIn: "Couper Alfred en parlant, avec un casque",
    liveNotRead: "Les réglages de la conversation à la voix n’ont pas pu être lus",
    liveIdles: {
      "15": "15 s",
      "30": "30 s",
      "60": "1 min",
      "120": "2 min",
      "0": "Jamais",
    },
  },
  conversationDeleted: "La conversation de cette question a été supprimée : la réponse n’est envoyée nulle part.",
  conversationUnreadable: "La conversation de la pastille n’a pas pu être lue : rien n’a été envoyé.",
  conversationArchived: "La conversation de cette question est archivée : désarchivez-la pour répondre.",
  reloadedWhileRunning: "Demande interrompue : la fenêtre d’Alfred s’est rechargée.",
  reloadedWhileQueued: "Demande pas partie : la fenêtre d’Alfred s’est rechargée. Elle attend dans la conversation.",
};

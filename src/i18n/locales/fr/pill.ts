/** Libellés de la pastille d’Alfred (AP-2 à AP-5), en français : la référence des autres langues (`../<langue>/pill.ts`). */
export const pill = {
  name: "Alfred",
  idle: "Je vous écoute dès que vous parlez",
  listening: "Je vous écoute…",
  typingPlaceholder: "Demandez à Alfred…",
  typingLabel: "Message pour Alfred",
  changePlaceholder: "Que faut-il changer ?",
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
  conversationTitle: "Pastille",
  work: {
    step: (position: number, total: number) => `Étape ${position} sur ${total}`,
    works: (agent: string) => `${agent} travaille`,
  },
  /** À la suite du nom de l’agent : « Mails se repose ». */
  agents: {
    rests: "se repose",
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
    field: (label: string, value: string) => `${label} : ${value}`,
    sources: "Repris de la mémoire",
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
    title: "Pastille et voix",
    description:
      "Partout sur l’ordinateur, même quand Alfred est caché. Cliquez sur un raccourci, puis appuyez sur les touches.",
    notRead: "Les raccourcis de la pastille n’ont pas pu être lus",
    notActive: (label: string) => `Le raccourci « ${label} » n’est pas actif`,
    actions: {
      pill: {
        label: "Dicter à Alfred",
        description:
          "Maintenu : parlez, puis relâchez pour envoyer. Appui court : le micro s’ouvre, un second appui envoie. Échap annule.",
      },
      dictate: {
        label: "Dicter à Alfred, autre touche",
        description:
          "Maintenu : parlez, puis relâchez pour envoyer. Appui court : le micro s’ouvre, un second appui envoie. Échap annule.",
      },
      write: { label: "Écrire à Alfred", description: "La pastille s’ouvre, prête pour la saisie au clavier." },
      live: {
        label: "Parler en continu",
        description: "La conversation à la voix commence ; un second appui ou Échap la finit.",
      },
      bar: {
        label: "Voir les agents",
        description:
          "Les agents s’ouvrent à côté de l’icône d’Alfred, avec ce qu’ils font. Un second appui les referme.",
      },
      meeting: {
        label: "Répondre en réunion",
        description:
          "Pendant une réunion enregistrée par Alfred : il repère la question posée et prépare une réponse courte. « Dire » la fait entendre dans la réunion, à sa voix et en son nom. Un second appui ou Échap annule.",
      },
    },
  },
  settings: {
    title: "Pastille",
    description:
      "Parlez à Alfred sans ouvrir sa fenêtre : il répond à côté de son icône, près de l’heure. Ses touches se règlent dans « Raccourcis ».",
    showActivities: "Montrer ce qu’Alfred fait en arrière-plan",
    showActivitiesDescription: "Écouter une réunion, lire, attendre : l’anneau de l’icône tourne tant que cela dure.",
    activitiesNotRead: "Le réglage des activités n’a pas pu être lu",
    live: "Conversation à la voix",
    liveDescription:
      "Appuyez sur le raccourci « Parler en continu », ou choisissez-le dans le menu de l’icône : parlez, Alfred répond à voix haute puis vous réécoute. « C’est bon », Échap ou le raccourci finissent.",
    liveSilence: "Fin d’une phrase",
    liveSilenceDescription: "Le silence après lequel votre phrase part à Alfred.",
    liveIdle: "Arrêt sans parole",
    liveIdleDescription: "La conversation se termine quand personne ne parle pendant ce temps.",
    liveBargeIn: "Couper Alfred en parlant",
    liveBargeInDescription:
      "Au casque seulement : sans casque, le micro entendrait Alfred. Sinon, « Arrêter la voix » dans la pastille.",
    liveNotRead: "Les réglages de la conversation à la voix n’ont pas pu être lus",
    liveSilences: {
      "600": "0,6 seconde",
      "800": "0,8 seconde",
      "900": "0,9 seconde",
      "1200": "1,2 seconde",
      "1600": "1,6 seconde",
    },
    liveIdles: {
      "15": "15 secondes",
      "30": "30 secondes",
      "60": "1 minute",
      "120": "2 minutes",
      "0": "Jamais",
    },
  },
  conversationDeleted: "La conversation de cette question a été supprimée : la réponse n’est envoyée nulle part.",
  conversationUnreadable: "La conversation de la pastille n’a pas pu être lue : rien n’a été envoyé.",
  conversationArchived: "La conversation de cette question est archivée : désarchivez-la pour répondre.",
  reloadedWhileRunning: "Demande interrompue : la fenêtre d’Alfred s’est rechargée.",
  reloadedWhileQueued: "Demande pas partie : la fenêtre d’Alfred s’est rechargée. Elle attend dans la conversation.",
};

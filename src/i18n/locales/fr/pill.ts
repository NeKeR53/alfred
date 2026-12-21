/** Libellés de la pastille d’Alfred (AP-2 à AP-5), en français : la référence des autres langues (`../<langue>/pill.ts`). */
export const pill = {
  name: "Alfred",
  idle: "Je vous écoute dès que vous parlez",
  listening: "Je vous écoute…",
  typingPlaceholder: "Demandez à Alfred…",
  typingLabel: "Message pour Alfred",
  changePlaceholder: "Que faut-il changer ?",
  thinking: "Alfred réfléchit…",
  done: "C’est noté.",
  open: "Ouvrir",
  close: "Fermer",
  send: "Envoyer",
  write: "Écrire",
  showMe: "Montre-moi",
  conversationTitle: "Pastille",
  work: {
    step: (position: number, total: number) => `Étape ${position} sur ${total}`,
    works: (agent: string) => `${agent} travaille`,
  },
  card: {
    region: "Réponse d’Alfred",
    answer: "Voici ma réponse.",
    failed: "Je n’ai pas pu finir.",
    report: "Le travail est fini.",
    failure: "Échec",
  },
  approval: {
    context: "Accord demandé",
    allow: "Autoriser",
    allowAlways: "Toujours ici",
    deny: "Refuser",
    see: "Voir",
    hint: "ou dites « autorise »",
  },
  preview: {
    ask: (action: string) => `${action} ?`,
    hint: (action: string) => `ou dites « ${action.toLowerCase()} »`,
    noAction: "Rien à envoyer : fermez ou demandez une modification.",
    change: "Modifier",
    cancel: "Annuler",
    sources: "Repris de la mémoire",
  },
  live: {
    listening: "Je vous écoute. Dites « c’est bon » pour finir.",
    end: "Terminer",
    stopVoice: "Arrêter la voix",
  },
  meeting: {
    context: "Question en réunion",
    answerLabel: "Réponse préparée",
    searching: "Je cherche…",
    say: "Dire",
    cancel: "Annuler",
    speaking: "Alfred parle dans la réunion…",
    done: "C’est dit dans la réunion.",
    failed: "Alfred n’a rien à proposer.",
  },
  activities: {
    stop: "Arrêter",
    open: "Ouvrir",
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
        label: "Ouvrir la pastille",
        description:
          "Maintenu : dictez, puis relâchez pour envoyer. Appui court : parlez, la phrase part au silence. Double appui : parlez en continu. Échap ferme.",
      },
      dictate: {
        label: "Dicter à Alfred",
        description:
          "Maintenu : parlez, puis relâchez pour envoyer. Appui court : le micro reste ouvert, un second appui envoie. Échap annule.",
      },
      write: { label: "Écrire à Alfred", description: "La pastille s’ouvre, prête pour la saisie au clavier." },
      live: {
        label: "Parler en continu",
        description: "La conversation à la voix commence ; un second appui ou Échap la finit.",
      },
      bar: {
        label: "Afficher ou masquer la pastille",
        description:
          "La pastille reste à l’écran, sauf si vous la masquez ici. Une réponse, une question ou un autre raccourci la fait revenir. Échap ne la masque pas.",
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
      "Parlez à Alfred sans ouvrir sa fenêtre : une pastille reste en bas de l’écran. Ses touches se règlent dans « Raccourcis ».",
    showActivities: "Montrer ce qu’Alfred fait en arrière-plan",
    showActivitiesDescription: "Écouter une réunion, lire, attendre : la pastille le montre tant que cela dure.",
    activitiesNotRead: "Le réglage des activités n’a pas pu être lu",
    live: "Conversation à la voix",
    liveDescription:
      "Appuyez deux fois sur le raccourci, ou « Parler en continu » dans le menu de l’icône : parlez, Alfred répond à voix haute puis vous réécoute. « C’est bon », Échap ou le raccourci finissent.",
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
};

/** Testi della bolla di Alfred (AP-2 a AP-5), in italiano. Riferimento: `../fr/pill.ts`. */
export const pill = {
  name: "Alfred",
  idle: "La ascolto appena parla",
  listening: "La ascolto…",
  typingPlaceholder: "Chieda ad Alfred…",
  typingLabel: "Messaggio per Alfred",
  changePlaceholder: "Che cosa va cambiato?",
  thinking: "Alfred sta pensando…",
  done: "Preso nota.",
  open: "Apri",
  close: "Chiudi",
  send: "Invia",
  write: "Scrivi",
  showMe: "Mostrami",
  conversationTitle: "Bolla",
  work: {
    step: (position: number, total: number) => `Passo ${position} di ${total}`,
    works: (agent: string) => `${agent} sta lavorando`,
  },
  card: {
    region: "Risposta di Alfred",
    answer: "Ecco la mia risposta.",
    failed: "Non sono riuscito a finire.",
    report: "Il lavoro è finito.",
    failure: "Non riuscito",
  },
  muted: {
    call: "Sto zitto: è in corso una chiamata",
    mic: "Sto zitto: un'altra app usa il micro",
    sound: "Sto zitto: dagli altoparlanti esce del suono",
  },
  approval: {
    context: "Serve un consenso",
    allow: "Consenti",
    allowAlways: "Sempre qui",
    deny: "Rifiuta",
    see: "Vedi",
    hint: "oppure dica «consenti»",
  },
  preview: {
    field: (label: string, value: string) => `${label}: ${value}`,
    sources: "Ripreso dalla memoria",
  },
  live: {
    listening: "La ascolto. Dica «è tutto» per finire.",
    end: "Termina",
    stopVoice: "Ferma la voce",
  },
  meeting: {
    context: "Domanda in riunione",
    answerLabel: "Risposta preparata",
    searching: "Sto cercando…",
    say: "Di’",
    cancel: "Annulla",
    speaking: "Alfred sta parlando nella riunione…",
    done: "Detto nella riunione.",
    failed: "Alfred non ha nulla da proporre.",
  },
  activities: {
    stop: "Ferma",
    open: "Apri",
    stopFailed: "Non è stato possibile fermare l’attività.",
  },
  shortcuts: {
    title: "Bolla e voce",
    description:
      "Ovunque sul computer, anche quando Alfred è nascosto. Faccia clic su una scorciatoia, poi prema i tasti.",
    notRead: "Impossibile leggere le scorciatoie della bolla",
    notActive: (label: string) => `La scorciatoia «${label}» non è attiva`,
    actions: {
      pill: {
        label: "Dettare ad Alfred",
        description:
          "Tenuta premuta: parli, poi rilasci per inviare. Pressione breve: il microfono si apre, una seconda pressione invia. Esc annulla.",
      },
      dictate: {
        label: "Dettare ad Alfred, altro tasto",
        description:
          "Tenuta premuta: parli, poi rilasci per inviare. Pressione breve: il microfono si apre, una seconda pressione invia. Esc annulla.",
      },
      write: { label: "Scrivere ad Alfred", description: "La bolla si apre, pronta per la digitazione." },
      live: {
        label: "Parlare di continuo",
        description: "La conversazione a voce inizia; una seconda pressione o Esc la termina.",
      },
      bar: {
        label: "Mostrare o nascondere la bolla",
        description:
          "La bolla resta sullo schermo, a meno che non la nasconda qui. Una risposta, una domanda o un’altra scorciatoia la fa tornare. Esc non la nasconde.",
      },
      meeting: {
        label: "Rispondi in riunione",
        description:
          "Durante una riunione registrata da Alfred: individua la domanda posta e prepara una risposta breve. «Di’» la fa sentire nella riunione, con la sua voce e a suo nome. Una seconda pressione o Esc annulla.",
      },
    },
  },
  settings: {
    title: "Bolla",
    description:
      "Parli con Alfred senza aprire la sua finestra: una bolla resta in fondo allo schermo. I suoi tasti si impostano in «Scorciatoie».",
    showActivities: "Mostra cosa fa Alfred in background",
    showActivitiesDescription: "Ascoltare una riunione, leggere, attendere: la bolla lo mostra finché dura.",
    activitiesNotRead: "Non è stato possibile leggere l’impostazione delle attività",
    live: "Conversazione a voce",
    liveDescription:
      "Prema la scorciatoia «Parlare di continuo», o la scelga nel menu dell’icona: parli, Alfred risponde ad alta voce e poi riascolta. «È tutto», Esc o la scorciatoia terminano.",
    liveSilence: "Fine di una frase",
    liveSilenceDescription: "Il silenzio dopo il quale la tua frase va ad Alfred.",
    liveIdle: "Arresto senza parole",
    liveIdleDescription: "La conversazione finisce quando nessuno parla per questo tempo.",
    liveBargeIn: "Interrompere Alfred parlando",
    liveBargeInDescription:
      "Solo con le cuffie: senza, il microfono sentirebbe Alfred. Altrimenti, «Ferma la voce» nella bolla.",
    liveNotRead: "Non è stato possibile leggere le impostazioni della conversazione a voce",
    liveSilences: {
      "600": "0,6 secondi",
      "800": "0,8 secondi",
      "900": "0,9 secondi",
      "1200": "1,2 secondi",
      "1600": "1,6 secondi",
    },
    liveIdles: {
      "15": "15 secondi",
      "30": "30 secondi",
      "60": "1 minuto",
      "120": "2 minuti",
      "0": "Mai",
    },
  },
  conversationDeleted:
    "La conversazione di questa domanda è stata eliminata: la risposta non viene inviata da nessuna parte.",
  conversationUnreadable: "Non è stato possibile leggere la conversazione della bolla: non è stato inviato nulla.",
  conversationArchived: "La conversazione di questa domanda è archiviata: la ripristini per rispondere.",
};

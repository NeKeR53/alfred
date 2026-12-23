/** Testi della bolla di Alfred (AP-2 a AP-5), in italiano. Riferimento: `../fr/pill.ts`. */
export const pill = {
  name: "Alfred",
  idle: "La ascolto appena parla",
  listening: "La ascolto…",
  typingPlaceholder: "Chieda ad Alfred…",
  typingLabel: "Messaggio per Alfred",
  changePlaceholder: "Che cosa va cambiato?",
  thinking: "Alfred sta pensando…",
  done: "Preso nota",
  failed: "Non sono riuscito a finire",
  report: "Il lavoro è finito",
  later: "Più tardi",
  other: "Altro",
  /** « Mails s’en occupe ». */
  handles: "se ne occupa",
  entrusted: "È stato affidato",
  /** « Mails n’a pas pu finir ». */
  failedWork: "non è riuscito a finire",
  waiting: (count: number) => (count > 1 ? `Altre ${count} domande in attesa` : "Un’altra domanda in attesa"),
  open: "Apri",
  close: "Chiudi",
  send: "Invia",
  write: "Scrivi",
  conversationTitle: "Bolla",
  work: {
    step: (position: number, total: number) => `Passo ${position} di ${total}`,
    works: (agent: string) => `${agent} sta lavorando`,
  },
  /** À la suite du nom de l’agent : « Mails se repose ». */
  agents: {
    rests: "riposa",
    works: "lavora",
    failed: "non è riuscito a finire",
    tasks: (count: number) => `segue ${count} attività`,
    working: (names: string) => `${names} lavorano`,
  },
  muted: {
    call: "Sto zitto: è in corso una chiamata",
    mic: "Sto zitto: un'altra app usa il micro",
    sound: "Sto zitto: dagli altoparlanti esce del suono",
    quiet: "Parlo solo se mi parli: «Non disturbare» è attivo",
  },
  approval: {
    allow: "Consenti",
    allowAlways: "Sempre qui",
    deny: "Rifiuta",
    see: "Vedi",
  },
  preview: {
    field: (label: string, value: string) => `${label}: ${value}`,
    sources: "Ripreso dalla memoria",
  },
  live: {
    listening: "La ascolto. Dica «è tutto» per finire.",
    end: "Termina",
  },
  meeting: {
    context: "Domanda in riunione",
    searching: "Sto cercando…",
    say: "Di’",
    cancel: "Annulla",
    speaking: "Alfred sta parlando nella riunione…",
    done: "Detto nella riunione",
    failed: "Alfred non ha nulla da proporre",
  },
  activities: {
    stop: "Ferma",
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
        label: "Vedere gli agenti",
        description:
          "Gli agenti si aprono accanto all’icona di Alfred, con quello che fanno. Una seconda pressione li chiude.",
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
      "Parli con Alfred senza aprire la sua finestra: risponde accanto alla sua icona, vicino all’ora. I suoi tasti si impostano in «Scorciatoie».",
    showActivities: "Mostra cosa fa Alfred in background",
    showActivitiesDescription: "Ascoltare una riunione, leggere, attendere: l’anello dell’icona gira finché dura.",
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
  reloadedWhileRunning: "Richiesta interrotta: la finestra di Alfred è stata ricaricata.",
  reloadedWhileQueued: "Richiesta non inviata: la finestra di Alfred è stata ricaricata. Attende nella conversazione.",
};

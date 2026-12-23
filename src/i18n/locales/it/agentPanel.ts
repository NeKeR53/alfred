import type { agentPanel as reference } from "../fr/agentPanel";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés du panneau d’un agent en italien. Mêmes clés et arguments que `../fr/agentPanel.ts`. */
export const agentPanel: typeof reference = {
  failed: "Errore",
  paused: "In pausa",
  /** Une lecture en panne ; la raison est dessous. */
  notRead: {
    work: "Lavori non letti",
    questions: "Domande non lette",
    automations: "Automazioni non lette",
    exchanges: "Scambi non letti",
  },
  states: { waiting: "Ti aspetta", working: "Al lavoro", idle: "Disponibile" },
  identity: {
    defaultModel: "Modello predefinito",
    sandboxActive: "Sandbox attiva",
    sandboxOpen: "Accesso completo",
    sandboxLimited: {
      claudeOutsideWorkspace: "Senza sandbox fuori dalla sua cartella",
      codexWindowsAsk: "Senza sandbox su Windows",
      codexFullAuto: "Senza sandbox in autonomia totale",
    },
  },
  now: {
    questionGone: "Domanda non mostrata",
    see: "Vedi",
    notStopped: "Attività non fermata",
  },
  /** Fiche, réglée sur place : noms de ses blocs, et ce qui s’y fait. */
  card: {
    automations: "Automazioni",
    tools: "Moduli e skill",
    addTool: "Aggiungi un modulo o una skill",
    remove: "Rimuovi",
    access: "Accesso e modello",
    rules: "Regole",
    all: "Tutte le sue impostazioni",
    notSaved: "Impostazione non salvata",
    timeNotSaved: "Ora non salvata",
  },
  exchanges: {
    title: "Scambi passati",
    kinds: {
      missionReceived: (peer: string) => `Missione da ${peer}`,
      missionConfided: (peer: string) => `Missione affidata a ${peer}`,
      missionRequested: (peer: string) => `Missione chiesta per ${peer}`,
      missionRequestedFor: (peer: string) => `Missione chiesta da ${peer}`,
      missionRequestReceived: (peer: string) => `Richiesta da ${peer}`,
      question: (peer: string, out: boolean) => (out ? `Domanda a ${peer}` : `Domanda da ${peer}`),
      information: (peer: string, out: boolean) => (out ? `Informazione a ${peer}` : `Informazione da ${peer}`),
      answer: (peer: string, out: boolean) => (out ? `Risposta a ${peer}` : `Risposta da ${peer}`),
    },
    statuses: {
      running: "In corso",
      waiting: "In attesa",
      done: "Conclusa",
      failed: "Errore",
      declined: "Rifiutata",
      accepted: "Affidata",
      pending: "Da decidere",
    },
  },
  memory: {
    title: "Memoria",
    open: "Apri il taccuino",
    modalTitle: (name: string) => `Taccuino di ${name}`,
    modalDescription: "Sola lettura: solo l’agente scrive nel suo taccuino.",
    note: "Nota",
    reading: "Lettura del taccuino…",
    notRead: "Taccuino non letto",
    empty: "Il taccuino è vuoto.",
  },
  session: {
    title: "Sessione",
    fillText: (turns: number, percent: number) => `${turns} ${plural(turns, "turno", "turni")} · piena al ${percent}%`,
    pending: "Sessione nuova al prossimo messaggio",
    freshStart: "Ricomincia da capo",
    freshReason: "Chiesto dall’utente",
    freshDone: "La prossima richiesta parte in una sessione nuova",
    freshDoneDescription: "Il filo resta intero; l’agente riceve i suoi riassunti e la sua memoria.",
    nearlyFull: "Sessione quasi piena",
  },
};

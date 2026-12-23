import type { agentPanel as reference } from "../fr/agentPanel";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés du panneau d’un agent en allemand. Mêmes clés et arguments que `../fr/agentPanel.ts`. */
export const agentPanel: typeof reference = {
  failed: "Fehler",
  paused: "Pausiert",
  /** Une lecture en panne ; la raison est dessous. */
  notRead: {
    work: "Arbeiten nicht gelesen",
    questions: "Fragen nicht gelesen",
    automations: "Automatisierungen nicht gelesen",
    exchanges: "Austausch nicht gelesen",
  },
  states: { waiting: "Wartet auf Sie", working: "Bei der Arbeit", idle: "Verfügbar" },
  identity: {
    defaultModel: "Standardmodell",
    sandboxActive: "Sandbox aktiv",
    sandboxOpen: "Voller Zugriff",
    sandboxLimited: {
      claudeOutsideWorkspace: "Keine Sandbox außerhalb seines Ordners",
      codexWindowsAsk: "Keine Sandbox unter Windows",
      codexFullAuto: "Keine Sandbox bei voller Autonomie",
    },
  },
  now: {
    questionGone: "Frage nicht angezeigt",
    see: "Ansehen",
    notStopped: "Aktivität nicht gestoppt",
  },
  /** Fiche, réglée sur place : noms de ses blocs, et ce qui s’y fait. */
  card: {
    automations: "Automatisierungen",
    tools: "Module und Skills",
    addTool: "Modul oder Skill hinzufügen",
    remove: "Entfernen",
    access: "Zugriff und Modell",
    rules: "Regeln",
    all: "Alle Einstellungen",
    notSaved: "Einstellung nicht gespeichert",
    timeNotSaved: "Uhrzeit nicht gespeichert",
  },
  exchanges: {
    title: "Früherer Austausch",
    kinds: {
      missionReceived: (peer: string) => `Auftrag von ${peer}`,
      missionConfided: (peer: string) => `Auftrag an ${peer}`,
      missionRequested: (peer: string) => `Auftrag erbeten für ${peer}`,
      missionRequestedFor: (peer: string) => `Auftrag erbeten von ${peer}`,
      missionRequestReceived: (peer: string) => `Anfrage von ${peer}`,
      question: (peer: string, out: boolean) => (out ? `Frage an ${peer}` : `Frage von ${peer}`),
      information: (peer: string, out: boolean) => (out ? `Information an ${peer}` : `Information von ${peer}`),
      answer: (peer: string, out: boolean) => (out ? `Antwort an ${peer}` : `Antwort von ${peer}`),
    },
    statuses: {
      running: "Läuft",
      waiting: "Wartet",
      done: "Erledigt",
      failed: "Fehler",
      declined: "Abgelehnt",
      accepted: "Übergeben",
      pending: "Zu entscheiden",
    },
  },
  memory: {
    title: "Gedächtnis",
    open: "Notizbuch öffnen",
    modalTitle: (name: string) => `Notizbuch von ${name}`,
    modalDescription: "Nur lesen: Nur der Agent schreibt in sein Notizbuch.",
    note: "Notiz",
    reading: "Notizbuch wird gelesen…",
    notRead: "Notizbuch nicht gelesen",
    empty: "Das Notizbuch ist leer.",
  },
  session: {
    title: "Sitzung",
    fillText: (turns: number, percent: number) => `${turns} ${plural(turns, "Runde", "Runden")} · zu ${percent} % voll`,
    pending: "Neue Sitzung bei der nächsten Nachricht",
    freshStart: "Neu beginnen",
    freshReason: "Vom Benutzer gewünscht",
    freshDone: "Die nächste Anfrage startet eine neue Sitzung",
    freshDoneDescription: "Der Verlauf bleibt ganz; der Agent erhält seine Zusammenfassungen und sein Gedächtnis.",
    nearlyFull: "Sitzung fast voll",
  },
};

import type { agentPanel as reference } from "../fr/agentPanel";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés du panneau d’un agent en anglais. Mêmes clés et arguments que `../fr/agentPanel.ts`. */
export const agentPanel: typeof reference = {
  failed: "Failed",
  paused: "Paused",
  /** Une lecture en panne ; la raison est dessous. */
  notRead: {
    work: "Work not read",
    questions: "Questions not read",
    automations: "Automations not read",
    exchanges: "Exchanges not read",
  },
  states: { waiting: "Waiting for you", working: "Working", idle: "Available" },
  identity: {
    defaultModel: "Default model",
    sandboxActive: "Sandbox on",
    sandboxOpen: "Full access",
    sandboxLimited: {
      claudeOutsideWorkspace: "No sandbox outside its folder",
      codexWindowsAsk: "No sandbox on Windows",
      codexFullAuto: "No sandbox in full autonomy",
    },
  },
  now: {
    questionGone: "Question not shown",
    see: "View",
    notStopped: "Activity not stopped",
  },
  /** Fiche, réglée sur place : noms de ses blocs, et ce qui s’y fait. */
  card: {
    automations: "Automations",
    tools: "Modules and skills",
    addTool: "Add a module or a skill",
    remove: "Remove",
    access: "Access and model",
    rules: "Rules",
    all: "All its settings",
    notSaved: "Setting not saved",
    timeNotSaved: "Time not saved",
  },
  exchanges: {
    title: "Past exchanges",
    kinds: {
      missionReceived: (peer: string) => `Mission from ${peer}`,
      missionConfided: (peer: string) => `Mission given to ${peer}`,
      missionRequested: (peer: string) => `Mission requested for ${peer}`,
      missionRequestedFor: (peer: string) => `Mission requested by ${peer}`,
      missionRequestReceived: (peer: string) => `Request from ${peer}`,
      question: (peer: string, out: boolean) => (out ? `Question to ${peer}` : `Question from ${peer}`),
      information: (peer: string, out: boolean) => (out ? `Information to ${peer}` : `Information from ${peer}`),
      answer: (peer: string, out: boolean) => (out ? `Answer to ${peer}` : `Answer from ${peer}`),
    },
    statuses: {
      running: "Running",
      waiting: "Waiting",
      done: "Done",
      failed: "Failed",
      declined: "Declined",
      accepted: "Given",
      pending: "To decide",
    },
  },
  memory: {
    title: "Memory",
    open: "Open the notebook",
    modalTitle: (name: string) => `${name}’s notebook`,
    modalDescription: "Read only: only the agent writes in its notebook.",
    note: "Note",
    reading: "Reading the notebook…",
    notRead: "Notebook not read",
    empty: "The notebook is empty.",
  },
  session: {
    title: "Session",
    fillText: (turns: number, percent: number) => `${turns} ${plural(turns, "turn", "turns")} · ${percent}% full`,
    pending: "New session at the next message",
    freshStart: "Start fresh",
    freshReason: "Asked by the user",
    freshDone: "The next request starts a new session",
    freshDoneDescription: "The thread stays whole; the agent gets its summaries and its memory.",
    nearlyFull: "Session nearly full",
  },
};

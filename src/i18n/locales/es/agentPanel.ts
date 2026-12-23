import type { agentPanel as reference } from "../fr/agentPanel";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés du panneau d’un agent en espagnol. Mêmes clés et arguments que `../fr/agentPanel.ts`. */
export const agentPanel: typeof reference = {
  failed: "Error",
  paused: "En pausa",
  /** Une lecture en panne ; la raison est dessous. */
  notRead: {
    work: "Trabajos no leídos",
    questions: "Preguntas no leídas",
    automations: "Automatizaciones no leídas",
    exchanges: "Intercambios no leídos",
  },
  states: { waiting: "Le espera", working: "Trabajando", idle: "Disponible" },
  identity: {
    defaultModel: "Modelo por defecto",
    sandboxActive: "Entorno aislado activo",
    sandboxOpen: "Acceso completo",
    sandboxLimited: {
      claudeOutsideWorkspace: "Sin entorno aislado fuera de su carpeta",
      codexWindowsAsk: "Sin entorno aislado en Windows",
      codexFullAuto: "Sin entorno aislado en autonomía total",
    },
  },
  now: {
    questionGone: "Pregunta no mostrada",
    see: "Ver",
    notStopped: "Actividad no detenida",
  },
  /** Fiche, réglée sur place : noms de ses blocs, et ce qui s’y fait. */
  card: {
    automations: "Automatizaciones",
    tools: "Módulos y skills",
    addTool: "Añadir un módulo o una skill",
    remove: "Quitar",
    access: "Acceso y modelo",
    rules: "Reglas",
    all: "Todos sus ajustes",
    notSaved: "Ajuste no guardado",
    timeNotSaved: "Hora no guardada",
  },
  exchanges: {
    title: "Intercambios pasados",
    kinds: {
      missionReceived: (peer: string) => `Misión de ${peer}`,
      missionConfided: (peer: string) => `Misión confiada a ${peer}`,
      missionRequested: (peer: string) => `Misión pedida para ${peer}`,
      missionRequestedFor: (peer: string) => `Misión pedida por ${peer}`,
      missionRequestReceived: (peer: string) => `Petición de ${peer}`,
      question: (peer: string, out: boolean) => (out ? `Pregunta a ${peer}` : `Pregunta de ${peer}`),
      information: (peer: string, out: boolean) => (out ? `Información a ${peer}` : `Información de ${peer}`),
      answer: (peer: string, out: boolean) => (out ? `Respuesta a ${peer}` : `Respuesta de ${peer}`),
    },
    statuses: {
      running: "En curso",
      waiting: "En espera",
      done: "Terminada",
      failed: "Error",
      declined: "Rechazada",
      accepted: "Confiada",
      pending: "Por decidir",
    },
  },
  memory: {
    title: "Memoria",
    open: "Abrir el cuaderno",
    modalTitle: (name: string) => `Cuaderno de ${name}`,
    modalDescription: "Solo lectura: solo el agente escribe en su cuaderno.",
    note: "Nota",
    reading: "Leyendo el cuaderno…",
    notRead: "Cuaderno no leído",
    empty: "El cuaderno está vacío.",
  },
  session: {
    title: "Sesión",
    fillText: (turns: number, percent: number) =>
      `${turns} ${plural(turns, "turno", "turnos")} · llena al ${percent} %`,
    pending: "Sesión nueva en el próximo mensaje",
    freshStart: "Empezar de cero",
    freshReason: "Pedido por el usuario",
    freshDone: "La próxima petición empieza una sesión nueva",
    freshDoneDescription: "El hilo sigue entero; el agente recibe sus resúmenes y su memoria.",
    nearlyFull: "Sesión casi llena",
  },
};

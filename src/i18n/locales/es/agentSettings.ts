import type { agentSettings as reference } from "../fr/agentSettings";

/** Libellés de la rubrique `agentSettings` en espagnol. Mêmes clés et arguments que `../fr/agentSettings.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const agentSettings: typeof reference = {
  autonomyLevels: {
    ask: {
      label: "Preguntar fuera de sus carpetas",
      description:
        "El agente lee y escribe sin preguntar en la carpeta del espacio de trabajo y en la carpeta de trabajo. Le presenta una tarjeta de consentimiento para ejecutar un comando, escribir en otro sitio o acceder a la red. Las funciones de sus módulos, envíos incluidos, se ejecutan sin tarjeta.",
    },
    auto: {
      label: "No preguntar nunca",
      description: "El agente nunca pregunta: comandos, escrituras y red, allí donde tenga permiso.",
    },
    strict: {
      label: "Preguntar siempre",
      description:
        "El agente le pide su consentimiento antes de cada escritura y cada comando, incluso en el espacio de trabajo.",
    },
  },
  sessions: {
    title: "Sesiones de los agentes",
    description:
      "Cada agente mantiene un solo hilo con usted. Detrás de ese hilo, empieza una sesión nueva cuando el último intercambio es antiguo, con sus resúmenes y su memoria.",
    after: "Nueva sesión después de",
    afterDescription: "Tiempo sin intercambio a partir del cual el agente no retoma la sesión anterior.",
    hours: (count: number) => `${count} h`,
    byDefault: (label: string) => `${label} (por defecto)`,
  },
  editor: {
    missingCommand: "Introduzca el comando que inicia el editor.",
    missingPlaceholder: (placeholder: string) => `Añada ${placeholder} para pasar la carpeta al editor.`,
    unclosedQuote: "Cierre las comillas del comando del editor.",
    title: "Editor de texto",
    description: "Abre la carpeta de trabajo de una conversación desde la barra de la página Agente.",
    enable: "Activar el editor de texto",
    command: "Comando de inicio",
    commandDescription: (placeholder: string) =>
      `Inserte ${placeholder} donde deba pasarse la carpeta. Las comillas son necesarias si la ruta contiene espacios.`,
  },
  harness: {
    checking: "Comprobando…",
    unknown: "Estado desconocido",
    checkFailed: (label: string, error: string) => `No se ha podido comprobar el estado de ${label}: ${error}`,
    notInstalled: "No instalado",
    notInstalledDescription: (label: string) =>
      `No se encuentra en este ordenador. Instale ${label} e inicie sesión en un terminal; Alfred lo detectará en la próxima comprobación.`,
    notLoggedIn: "Sin sesión iniciada",
    notLoggedInDescription: (label: string) => `Inicie sesión en ${label} en un terminal para que Alfred pueda usarlo.`,
    loggedIn: "Sesión iniciada",
    installed: "Instalado",
  },
  model: {
    notSecret: "No es un modelo secreto: márquelo en Ajustes → Modelos de IA.",
    notInstalled: (label: string) => `${label} (no instalado)`,
    default: "Modelo predeterminado",
    list: "Lista de modelos",
    label: "Modelo",
    chooseShown: "Elegir los modelos mostrados…",
    listUnavailable: (error: string) =>
      `Lista de modelos no disponible: ${error} Compruebe que el arnés está instalado y con la sesión iniciada.`,
  },
  effort: { label: "Razonamiento", default: "Razonamiento predeterminado" },
  shownModels: {
    title: (provider: string) => `Modelos de ${provider}`,
    description: (shown: number, total: number) =>
      `${shown} ${plural(shown, "mostrado", "mostrados")} de ${total}. Un modelo oculto sigue pudiéndose usar si ya está elegido.`,
    search: (provider: string) => `los modelos de ${provider}`,
    defaultReasoning: "razonamiento predeterminado",
    emptyTitle: "No se ha encontrado ningún modelo",
    emptyDescription: "Modifique su búsqueda.",
    showAll: "Mostrar todo",
    hideAll: "Ocultar todo",
  },
  shownCount: (shown: number, total: number) =>
    `${shown} ${plural(shown, "modelo mostrado", "modelos mostrados")} de ${total}`,
  chooseShownOf: (provider: string) => `Elegir los modelos mostrados de ${provider}`,
  harnesses: "Arneses",
  harnessesDescription:
    "Los programas que hacen funcionar sus agentes: Claude Code, Codex, OpenCode. La instalación y el inicio de sesión se hacen en un terminal.",
  checkAgain: "Volver a comprobar los arneses",
  noAgentTitle: "Ningún arnés instalado",
  noAgentDescription:
    "Instale Claude Code, Codex u OpenCode en este equipo e inicie sesión en un terminal. Luego vuelva a comprobar: el arnés aparecerá aquí y en el menú.",
  notSaved: "No se ha guardado el ajuste de los agentes",
  defaults: "Por defecto",
  defaultsDescription: "El modelo y el razonamiento de partida. Cada conversación puede cambiarlos.",
  conversations: "Conversaciones",
  conversationsDescription: "El arnés y el modelo que responden cuando usted abre una conversación.",
  titling: "Título de las conversaciones",
  titlingDescription: "El modelo que da un título a cada conversación.",
  pageModel: "Páginas y funciones",
  pageModelDescription: "Para resumir, clasificar o redactar desde sus páginas y sus funciones.",
  sameAsConversations: "Como las conversaciones",
  autonomy: "Autonomía",
  autonomyDefault: "Autonomía por defecto",
  autonomyDescription: "Lo que el agente puede hacer sin preguntarle. Cada conversación puede cambiarla.",
  archived: {
    title: "Conversaciones archivadas",
    titleWithCount: (count: number) => `Conversaciones archivadas · ${count}`,
    actionFailed: "La acción ha fallado.",
    restored: "Conversación restaurada",
    restoredDescription: (title: string) => `${title} vuelve a estar en la página Agente.`,
    deleteTitle: (title: string) => `¿Eliminar definitivamente «${title}»?`,
    deleteMessage:
      "Su registro y sus archivos de intercambio se borran y no podrán restaurarse. Lo que el agente creó en el espacio de trabajo se queda.",
    deleteConfirm: "Eliminar definitivamente",
    deleted: "Conversación eliminada",
    deletedAll: "Conversaciones eliminadas",
    deletedCount: (count: number) => `${count} ${plural(count, "conversación borrada", "conversaciones borradas")}.`,
    description: "Ocultas de la página Agente, sin borrar nada. Desarchivarlas las devuelve a la lista.",
    deleteAll: "Eliminar todo",
    deleteAllTitle: (count: number) => `¿Eliminar las ${count} conversaciones archivadas?`,
    deleteAllMessage:
      "Sus registros y sus archivos de intercambio se borran y no podrán restaurarse. Lo que los agentes crearon en el espacio de trabajo se queda.",
    empty: "Ninguna conversación archivada. Archive una conversación desde la página Agente.",
    subtitle: (provider: string, date: string) => `${provider} · archivada el ${date}`,
    unarchive: (title: string) => `Desarchivar ${title}`,
    deleteOne: (title: string) => `Eliminar definitivamente ${title}`,
  },
};

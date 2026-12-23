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
  /** Une fenêtre sans aucun modèle coché. */
  keepOneModel: "Conserve al menos un modelo",
  readsSecrets: "Puede leer los datos secretos",
  readsSecretsWith: (names: string) => `Puede leer los datos secretos: ${names}`,
  answers: "Para responderle",
  titles: "Para dar un título",
  forModules: "Para sus módulos",
  /** Ce qu’un agent fait sans demander. */
  rights: {
    title: "Un agente nuevo es",
    description: "Alfred también, y cada agente que sigue a Alfred.",
    strict: "Lo pregunta todo",
    ask: "Libre en sus carpetas",
    auto: "Libre en todas partes",
  },
  pause: "Empieza de nuevo, con su memoria, tras una pausa de",
  hours: (count: number) => `${count} h`,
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
  model: {
    notSecret: "No es un modelo secreto: márquelo en Ajustes › Modelos.",
    notInstalled: (label: string) => `${label} (no instalado)`,
    default: "Modelo predeterminado",
    list: "Lista de modelos",
    label: "Modelo",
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
  checkAgain: "Volver a comprobar los arneses",
  notSaved: "No se ha guardado el ajuste de los agentes",
  sameAsConversations: "Como las conversaciones",
  archived: {
    resume: "Retomar",
    title: "Conversaciones archivadas",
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
    deleteAll: "Eliminar todo",
    deleteAllTitle: (count: number) => `¿Eliminar las ${count} conversaciones archivadas?`,
    deleteAllMessage:
      "Sus registros y sus archivos de intercambio se borran y no podrán restaurarse. Lo que los agentes crearon en el espacio de trabajo se queda.",
  },
};

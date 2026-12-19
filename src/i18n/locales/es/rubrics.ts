import type { rubrics as reference } from "../fr/rubrics";

/** Rúbricas de los Ajustes en español. Mismas claves y argumentos que `../fr/rubrics.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const rubrics: typeof reference = {
  groups: {
    you: "Usted",
    space: "Este espacio de trabajo",
    assistant: "Asistente",
    extensions: "Extensiones",
    advanced: "Avanzado",
  },
  labels: {
    start: "Primeros pasos",
    appearance: "Apariencia",
    menu: "Menú izquierdo",
    shortcuts: "Atajos",
    voice: "Voz y dictado",
    background: "Segundo plano",
    spaces: "Espacios de trabajo",
    backups: "Copias de seguridad",
    transfer: "Exportar e importar",
    activity: "Actividad",
    agents: "Agente",
    conversations: "Conversaciones",
    aiModels: "Modelos de IA",
    memory: "Memoria",
    access: "Acceso y privacidad",
    modules: "Módulos",
    marketplaces: "Marketplaces",
    skills: "Skills",
    accounts: "Cuentas y claves",
    history: "Historial de ajustes",
    modelSource: "Origen de los modelos",
    textEditor: "Editor de texto",
    themes: "Temas personales",
    profile: "Perfil de creador",
    diagnostic: "Diagnóstico",
  },
  intros: {
    start: "Unos pasos para que Alfred trabaje para usted. Puede retomar cada uno más tarde.",
    appearance: "El idioma, los colores y el tamaño del texto. Todo se aplica al instante.",
    menu: "Lo que muestra el menú izquierdo, y en qué orden.",
    shortcuts: "Las teclas que abren lo que usa a menudo.",
    voice: "Hablar con Alfred en lugar de escribir, y escuchar su respuesta.",
    background: "Alfred puede seguir abierto sin su ventana: sus automatizaciones y conversaciones continúan.",
    spaces:
      "Cada espacio de trabajo es una carpeta. Guarda sus módulos, sus páginas y su historial. Pase de uno a otro cuando quiera.",
    backups: "Alfred copia los datos de sus módulos cada día, y antes de cada cambio importante de un módulo.",
    transfer: "Llévese los datos de un módulo en un archivo, o recupérelos desde un archivo.",
    activity: "Lo que funciona para usted, y lo que pide una acción.",
    agents: "El agente que trabaja para usted, su modelo y lo que hace sin preguntarle.",
    conversations:
      "Los modelos que titulan sus conversaciones y escriben sus páginas, y sus conversaciones archivadas.",
    aiModels: "Alfred usa modelos de IA para buscar, leer imágenes, escuchar y hablar. Elija dónde funcionan.",
    memory: "Lo que Alfred recuerda de sus intercambios, y lo que olvida.",
    access: "Lo que sus módulos pueden hacer, las carpetas que leen y los modelos reservados.",
    modules:
      "Los módulos añaden páginas y funciones a este espacio de trabajo. Instálelos con un clic; Alfred le guía después para configurarlos.",
    marketplaces: "Los catálogos donde encuentra módulos y skills.",
    skills: "Los conocimientos que usan sus agentes y sus módulos.",
    accounts: "Las cuentas y claves que usan sus módulos. Alfred las prueba antes de usarlas.",
    history: "Las versiones de los ajustes de este espacio de trabajo, guardadas en su historial.",
    modelSource: "De dónde descarga Alfred los modelos de IA que funcionan en este ordenador.",
    textEditor: "El editor que abre una carpeta cuando se lo pide a Alfred.",
    themes: "Sus propios temas de colores, guardados en una carpeta de este ordenador.",
    profile: "Lo que ve en Alfred: solo sus páginas, o también lo necesario para crear módulos.",
    diagnostic: "Herramientas para entender una ralentización.",
  },
  status: {
    spaceOpen: (name: string) => `«${name}» está abierto`,
    noSpace: "Ningún espacio de trabajo abierto",
    backedUpHere: (when: string) => `Última copia: ${when}, solo en este ordenador`,
    backedUpTwice: (when: string) => `Última copia: ${when}, con una copia en otra carpeta`,
    noBackup: "Ninguna copia por ahora",
    aiReady: (ready: number, total: number) =>
      `${ready} ${plural(ready, "función lista", "funciones listas")} de ${total}`,
    modules: (installed: number, waiting: number) =>
      waiting > 0
        ? `${installed} ${plural(installed, "módulo instalado", "módulos instalados")}, ${waiting} ${plural(waiting, "pide", "piden")} una acción`
        : `${installed} ${plural(installed, "módulo instalado", "módulos instalados")}, todo listo`,
    noModule: "Ningún módulo instalado",
  },
  start: {
    waiting: "Lo que pide una acción",
    waitingEmpty: "Nada pide una acción.",
    readFailed: "No se pudieron leer los módulos",
    loading: "Leyendo el estado de Alfred",
    space: "Elegir su espacio de trabajo",
    spaceDone: (name: string) => `«${name}» está abierto. Guarda sus módulos, sus páginas y su historial.`,
    spaceTodo: "Un espacio de trabajo es una carpeta que guarda sus módulos y sus páginas.",
    spaceAction: "Ver los espacios",
    agent: "Conectar un agente",
    agentTodo: "Instale Claude Code, Codex u OpenCode: el agente responde en la página Agente.",
    agentDone: (names: string, count: number) =>
      `${names} ${plural(count, "responde", "responden")} en la página Agente.`,
    agentAction: "Ver el agente",
    ai: "Elegir dónde funciona la IA",
    aiTodo: "En este ordenador, privado y gratuito, o mediante un servicio en línea, más potente.",
    aiDoneLocal: "La IA funciona en este ordenador.",
    aiDoneOnline: (host: string) => `La IA pasa por ${host}.`,
    aiAction: "Ver los modelos",
    module: "Instalar un primer módulo",
    moduleTodo: "Un módulo añade páginas y funciones: un seguimiento de tareas, sus notas, sus reuniones.",
    moduleDone: (count: number) =>
      `${count} ${plural(count, "módulo instalado", "módulos instalados")} en este espacio de trabajo.`,
    moduleAction: "Explorar los módulos",
    accounts: "Probar sus cuentas",
    accountsTodo: (count: number) =>
      `${count} ${plural(count, "cuenta aún no está lista", "cuentas aún no están listas")}. Alfred prueba una cuenta antes de usarla.`,
    accountsDone: "Todas sus cuentas están probadas y listas.",
    accountsAction: "Ver las cuentas",
    backups: "Poner sus copias a salvo",
    backupsTodo:
      "Alfred copia sus datos cada día en este ordenador. Añada una copia en un disco externo o en una carpeta sincronizada.",
    backupsDone: (folder: string) => `Una copia de sus datos va también a «${folder}».`,
    backupsAction: "Elegir una carpeta…",
    unreadable: (detail: string) => `No se pudo leer este estado: ${detail}`,
  },
  spaces: {
    yours: "Sus espacios",
    leave: "Salir de este espacio",
    welcome: "Ver de nuevo la bienvenida",
    welcomeDescription: "La presentación del primer inicio, para enseñársela a alguien.",
    closeNamed: (name: string) => `Cerrar «${name}»`,
  },
  backups: {
    setting: "Ajuste",
    list: (name: string) => `Copias del espacio «${name}»`,
    toDo: "Por hacer",
    copyIn: (folder: string) => `Una copia va también a «${folder}».`,
    copyNone: "Ninguna carpeta elegida. Un disco externo o una carpeta sincronizada le protege de una avería.",
  },
  transfer: {
    title: "Datos de un módulo",
    export: "Exportar los datos de un módulo",
    exportDescription: "Un archivo con sus tablas y sus archivos, para otro ordenador u otro espacio.",
    import: "Importar datos",
    importDescription: "Sustituye los datos de un módulo por los de un archivo exportado.",
    none: "Ningún módulo en este espacio de trabajo.",
  },
  ai: {
    place: "Espacio en el ordenador",
  },
  background: {
    keepOnClose: "Mantener Alfred en segundo plano al cerrar la ventana",
    keepOnCloseDescription:
      "La ventana se oculta y Alfred sigue trabajando. Su icono, junto al reloj, la vuelve a abrir; «Salir de Alfred» lo detiene.",
    launchAtLogin: "Abrir Alfred al iniciar sesión",
    launchAtLoginDescription: "Alfred se inicia oculto: solo aparece su icono, junto al reloj.",
    notRead: "Ajustes de segundo plano no leídos",
    loginNotRead: "Inicio con la sesión no leído",
  },
  diagnostic: {
    monitor: "Monitor de rendimiento",
    monitorDescription: "Mide lo que ralentiza la pantalla. También se abre con Ctrl+K.",
    open: "Abrir",
  },
  modules: {
    installed: "Instalados",
    discover: "Por descubrir en sus marketplaces",
    discoverEmpty: "Sus marketplaces no ofrecen otro módulo.",
    installedEmpty: "Ningún módulo instalado desde un marketplace.",
    describe: (version: string, marketplace: string) =>
      [version ? `versión ${version}` : "", marketplace ? `marketplace ${marketplace}` : ""]
        .filter(Boolean)
        .join(" · "),
    stepsLeft: (left: number) => `${left} ${plural(left, "paso por terminar", "pasos por terminar")}`,
    resume: "Retomar la configuración",
    settings: "Ajustes del módulo",
    details: (name: string) => `Ver la ficha de ${name}`,
  },
};

import type { rubrics as reference } from "../fr/rubrics";

/** Rúbricas de los Ajustes en español. Mismas claves y argumentos que `../fr/rubrics.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const rubrics: typeof reference = {
  groups: {
    you: "Usted",
    alfred: "Alfred",
    space: "Este espacio",
    computer: "Ordenador",
  },
  labels: {
    start: "Primeros pasos",
    appearance: "Apariencia",
    menu: "Menú",
    voice: "Voz",
    shortcuts: "Atajos",
    agents: "Agentes",
    models: "Modelos",
    memory: "Memoria",
    automations: "Automatizaciones",
    modules: "Módulos",
    skills: "Skills",
    accounts: "Cuentas",
    access: "Acceso",
    backups: "Copias de seguridad",
    spaces: "Espacios",
    system: "Sistema",
    workshop: "Taller",
    profile: "Perfil de creador",
  },
  tabs: {
    answer: "Responder",
    senses: "Ver, oír, buscar",
    installed: "Instalados",
    discover: "Descubrir",
  },
  back: "Volver a Alfred",
  ask: "Preguntar a Alfred",
  askFailed: "Pregunta no enviada",
  modulePages: "Páginas de este módulo",
  openPage: "Abrir",
  start: {
    waiting: "Lo que pide una acción",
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
    none: "Ninguna copia por ahora",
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
    waiting: "Por ver",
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

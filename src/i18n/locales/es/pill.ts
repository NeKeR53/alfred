/** Textos de la burbuja de Alfred (AP-2 a AP-5), en español. Referencia: `../fr/pill.ts`. */
export const pill = {
  name: "Alfred",
  idle: "Le escucho en cuanto hable",
  listening: "Le escucho…",
  typingPlaceholder: "Pregunte a Alfred…",
  typingLabel: "Mensaje para Alfred",
  changePlaceholder: "¿Qué hay que cambiar?",
  thinking: "Alfred está pensando…",
  done: "Anotado",
  failed: "No he podido terminar",
  report: "El trabajo está terminado",
  later: "Más tarde",
  other: "Otra cosa",
  /** « Mails s’en occupe ». */
  handles: "se encarga",
  entrusted: "Está encargado",
  /** « Mails n’a pas pu finir ». */
  failedWork: "no ha podido terminar",
  waiting: (count: number) => (count > 1 ? `${count} preguntas más esperan` : "1 pregunta más espera"),
  open: "Abrir",
  close: "Cerrar",
  send: "Enviar",
  write: "Escribir",
  conversationTitle: "Burbuja",
  work: {
    step: (position: number, total: number) => `Paso ${position} de ${total}`,
    works: (agent: string) => `${agent} está trabajando`,
  },
  /** À la suite du nom de l’agent : « Mails se repose ». */
  agents: {
    rests: "descansa",
    works: "trabaja",
    failed: "no ha podido terminar",
    tasks: (count: number) => `lleva ${count} tareas`,
    working: (names: string) => `${names} trabajan`,
  },
  muted: {
    call: "Me callo: hay una llamada en curso",
    mic: "Me callo: otra app usa el micro",
    sound: "Me callo: sale sonido por los altavoces",
    quiet: "Solo hablo si me hablas: «No molestar» está activo",
  },
  approval: {
    allow: "Permitir",
    allowAlways: "Siempre aquí",
    deny: "Rechazar",
    see: "Ver",
  },
  preview: {
    field: (label: string, value: string) => `${label}: ${value}`,
    sources: "Tomado de la memoria",
  },
  live: {
    listening: "Le escucho. Diga «eso es todo» para terminar.",
    end: "Terminar",
  },
  meeting: {
    context: "Pregunta en la reunión",
    searching: "Buscando…",
    say: "Decir",
    cancel: "Cancelar",
    speaking: "Alfred está hablando en la reunión…",
    done: "Dicho en la reunión",
    failed: "Alfred no tiene nada que proponer",
  },
  activities: {
    stop: "Detener",
    stopFailed: "No se ha podido detener la actividad.",
  },
  shortcuts: {
    title: "Burbuja y voz",
    description: "En todo el ordenador, incluso con Alfred oculto. Haga clic en un atajo y pulse las teclas.",
    notRead: "No se han podido leer los atajos de la burbuja",
    notActive: (label: string) => `El atajo «${label}» no está activo`,
    actions: {
      pill: {
        label: "Dictar a Alfred",
        description:
          "Mantenido: hable y suelte para enviar. Pulsación corta: el micrófono se abre, otra pulsación envía. Esc cancela.",
      },
      dictate: {
        label: "Dictar a Alfred, otra tecla",
        description:
          "Mantenido: hable y suelte para enviar. Pulsación corta: el micrófono se abre, otra pulsación envía. Esc cancela.",
      },
      write: { label: "Escribir a Alfred", description: "La burbuja se abre, lista para escribir." },
      live: {
        label: "Hablar sin parar",
        description: "Empieza la conversación por voz; otra pulsación o Esc la termina.",
      },
      bar: {
        label: "Ver los agentes",
        description: "Los agentes se abren junto al icono de Alfred, con lo que hacen. Otra pulsación los cierra.",
      },
      meeting: {
        label: "Responder en la reunión",
        description:
          "Durante una reunión grabada por Alfred: detecta la pregunta hecha y prepara una respuesta corta. «Decir» la hace oír en la reunión, con su voz y en su nombre. Una segunda pulsación o Esc cancela.",
      },
    },
  },
  settings: {
    title: "Burbuja",
    description:
      "Hable con Alfred sin abrir su ventana: responde junto a su icono, al lado de la hora. Sus teclas se ajustan en «Atajos».",
    showActivities: "Mostrar lo que Alfred hace en segundo plano",
    showActivitiesDescription: "Escuchar una reunión, leer, esperar: el anillo del icono gira mientras dura.",
    activitiesNotRead: "No se ha podido leer el ajuste de las actividades",
    live: "Conversación por voz",
    liveDescription:
      "Pulse el atajo «Hablar sin parar», o elíjalo en el menú del icono: hable, Alfred responde en voz alta y vuelve a escuchar. «Eso es todo», Esc o el atajo terminan.",
    liveSilence: "Fin de una frase",
    liveSilenceDescription: "El silencio tras el que su frase va a Alfred.",
    liveIdle: "Parada sin habla",
    liveIdleDescription: "La conversación termina cuando nadie habla durante este tiempo.",
    liveBargeIn: "Interrumpir a Alfred hablando",
    liveBargeInDescription:
      "Solo con auriculares: sin ellos, el micrófono oiría a Alfred. Si no, «Detener la voz» en la burbuja.",
    liveNotRead: "No se pudieron leer los ajustes de la conversación por voz",
    liveSilences: {
      "600": "0,6 segundos",
      "800": "0,8 segundos",
      "900": "0,9 segundos",
      "1200": "1,2 segundos",
      "1600": "1,6 segundos",
    },
    liveIdles: {
      "15": "15 segundos",
      "30": "30 segundos",
      "60": "1 minuto",
      "120": "2 minutos",
      "0": "Nunca",
    },
  },
  conversationDeleted: "La conversación de esta pregunta se ha eliminado: la respuesta no se envía a ningún sitio.",
  conversationUnreadable: "No se ha podido leer la conversación de la burbuja: no se ha enviado nada.",
  conversationArchived: "La conversación de esta pregunta está archivada: desarchívela para responder.",
  reloadedWhileRunning: "Solicitud interrumpida: la ventana de Alfred se ha recargado.",
  reloadedWhileQueued: "Solicitud no enviada: la ventana de Alfred se ha recargado. Espera en la conversación.",
};

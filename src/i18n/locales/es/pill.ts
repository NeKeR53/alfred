/** Textos de la burbuja de Alfred (AP-2 a AP-5), en español. Referencia: `../fr/pill.ts`. */
export const pill = {
  name: "Alfred",
  idle: "Le escucho en cuanto hable",
  listening: "Le escucho…",
  typingPlaceholder: "Pregunte a Alfred…",
  typingLabel: "Mensaje para Alfred",
  changePlaceholder: "¿Qué hay que cambiar?",
  thinking: "Alfred está pensando…",
  done: "Anotado.",
  open: "Abrir",
  close: "Cerrar",
  send: "Enviar",
  write: "Escribir",
  showMe: "Muéstramelo",
  conversationTitle: "Burbuja",
  work: {
    step: (position: number, total: number) => `Paso ${position} de ${total}`,
    works: (agent: string) => `${agent} está trabajando`,
  },
  card: {
    region: "Respuesta de Alfred",
    answer: "Esta es mi respuesta.",
    failed: "No he podido terminar.",
    report: "El trabajo está terminado.",
    failure: "Error",
  },
  approval: {
    context: "Se pide permiso",
    allow: "Permitir",
    allowAlways: "Siempre aquí",
    deny: "Rechazar",
    see: "Ver",
    hint: "o diga «permite»",
  },
  preview: {
    ask: (action: string) => `¿${action}?`,
    hint: (action: string) => `o diga «${action.toLowerCase()}»`,
    noAction: "Nada que enviar: cierre o pida un cambio.",
    change: "Modificar",
    cancel: "Cancelar",
    sources: "Tomado de la memoria",
  },
  live: {
    listening: "Le escucho. Diga «eso es todo» para terminar.",
    end: "Terminar",
    stopVoice: "Detener la voz",
  },
  meeting: {
    context: "Pregunta en la reunión",
    answerLabel: "Respuesta preparada",
    searching: "Buscando…",
    say: "Decir",
    cancel: "Cancelar",
    speaking: "Alfred está hablando en la reunión…",
    done: "Dicho en la reunión.",
    failed: "Alfred no tiene nada que proponer.",
  },
  activities: {
    stop: "Detener",
    open: "Abrir",
    stopFailed: "No se ha podido detener la actividad.",
  },
  shortcuts: {
    title: "Burbuja y voz",
    description: "En todo el ordenador, incluso con Alfred oculto. Haga clic en un atajo y pulse las teclas.",
    notRead: "No se han podido leer los atajos de la burbuja",
    notActive: (label: string) => `El atajo «${label}» no está activo`,
    actions: {
      pill: {
        label: "Abrir la burbuja",
        description:
          "Mantenido: dicte y suelte para enviar. Pulsación corta: hable, se envía al callar. Doble pulsación: hable sin parar. Esc cierra.",
      },
      dictate: {
        label: "Dictar a Alfred",
        description:
          "Mantenido: hable y suelte para enviar. Pulsación corta: el micrófono sigue abierto, otra pulsación envía. Esc cancela.",
      },
      write: { label: "Escribir a Alfred", description: "La burbuja se abre, lista para escribir." },
      live: {
        label: "Hablar sin parar",
        description: "Empieza la conversación por voz; otra pulsación o Esc la termina.",
      },
      bar: {
        label: "Mostrar u ocultar la burbuja",
        description:
          "La burbuja sigue en pantalla salvo que la oculte aquí. Una respuesta, una pregunta u otro atajo la hace volver. Esc no la oculta.",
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
      "Hable con Alfred sin abrir su ventana: una burbuja permanece en la parte inferior de la pantalla. Sus teclas se ajustan en «Atajos».",
    showActivities: "Mostrar lo que Alfred hace en segundo plano",
    showActivitiesDescription: "Escuchar una reunión, leer, esperar: la burbuja lo muestra mientras dura.",
    activitiesNotRead: "No se ha podido leer el ajuste de las actividades",
    live: "Conversación por voz",
    liveDescription:
      "Pulse dos veces el atajo, o «Hablar sin parar» en el menú del icono: hable, Alfred responde en voz alta y vuelve a escuchar. «Eso es todo», Esc o el atajo terminan.",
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
};

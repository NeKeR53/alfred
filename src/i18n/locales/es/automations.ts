import type { automations as reference } from "../fr/automations";

/** Libellés de la rubrique `automations` en espagnol. Mêmes clés et arguments que `../fr/automations.ts`. */
export const automations: typeof reference = {
  triggerCron: (cron: string) => `Planificación ${cron}`,
  triggerDaily: (time: string) => `Cada día a las ${time}`,
  triggerDays: (days: string, time: string) => `${days} a las ${time}`,
  triggerWebhook: "Llamada HTTP local",
  triggerScript: "Script",
  triggerContinuous: "En continuo",
  /** « 14:02 », ou le jour et l’heure. */
  listeningSince: (at: string) => `A la escucha desde ${at}`,
  triggerState: (state: string, params: string) => `Cuando cambia ${state}${params ? ` (${params})` : ""}`,
  timed: {
    once: (at: string) => `Una vez, ${at}`,
    onChange: "Cuando cambia una cita",
    rule: (minutes: number, offset: string, end: boolean, meeting: boolean, one: boolean) => {
      const what = one ? (meeting ? "la reunión" : "la cita") : meeting ? "cada reunión" : "cada cita";
      if (minutes === 0) return `Al ${end ? "final" : "inicio"} de ${what}`;
      const side = minutes < 0 ? "antes" : "después";
      if (end) return `${offset} ${side} del final de ${what}`;
      return minutes < 0 ? `${offset} antes de ${what}` : `${offset} después del inicio de ${what}`;
    },
    next: (at: string, side: "before" | "after" | "at", title: string) =>
      `Próxima: ${at}, ${side === "before" ? "antes de " : side === "after" ? "después de " : ""}«${title}»`,
    finished: {
      ok: (at: string) => `Hecha el ${at}`,
      error: (at: string) => `Con error el ${at}`,
      stopped: (at: string) => `Detenida el ${at}`,
      dropped: (at: string) => `Abandonada el ${at}`,
      cancelled: (at: string) => `Cita anulada, el ${at}`,
      running: (at: string) => `Iniciada el ${at}`,
    },
    done: "Hecha",
    group: "Hechas",
    upcoming: "Recordatorios y agenda",
    onceOption: "Una sola vez",
    onceDescription: "En una fecha y hora concretas.",
    calendarOption: "Según la agenda",
    calendarDescription: "Antes o después de una cita, o cuando cambia.",
    onceAt: "Fecha y hora",
    source: "Fuente de la agenda",
    sourceDescription: "El script de un agente que lee las citas. Pídalo al agente que lleva la agenda.",
    noSource: "Ningún script de agente. Pida al agente que lleva la agenda que escriba uno.",
    on: "Se ejecuta",
    onTime: "Antes o después de una cita",
    minutes: "Minutos",
    side: "Antes o después",
    before: "Antes",
    after: "Después",
    anchor: "Respecto a",
    start: "El inicio",
    end: "El final",
    title: "Título que contiene",
    withGuests: "Solo con invitados",
    allDay: "También los días completos",
  },
  actionFunction: (name: string) => `función ${name}`,
  actionSteps: (count: number, functions: string) => `${count} pasos: ${functions}`,
  actionScript: (name: string) => `script ${name}`,
  actionPageAgent: (page: string, existing: boolean, minutes: number) =>
    `agente de la página ${page}${existing ? " en una conversación existente" : ""}, ${minutes} min como máximo`,
  notSecretModel: (model: string) => `${model} no es un modelo secreto.`,
  pageDocument: "Documento de la página",
  pageDocumentText: (title: string, id: string) =>
    `Esta conversación trata del documento «${title}» de la página (identificador: ${id}).`,
  actionAgent: (existing: boolean, minutes: number) =>
    `agente${existing ? " en una conversación existente" : ""}, ${minutes} min como máximo`,

  functionMissingRuns: "Función no encontrada: las ejecuciones fallarán.",
  onEachCall: "En cada llamada a su dirección",
  functionMissingCalls: "Función no encontrada: las llamadas fallarán.",
  lastCallFailed: "La última llamada ha fallado: consulte el historial.",

  triggerData: "Datos del desencadenante",
  marker: (name: string) => `Desde la automatización «${name}»`,
  runImpossible: (title: string, why: string) => `Ejecución imposible: la conversación «${title}» ${why}.`,
  conversationDeleted: "se ha eliminado",
  conversationArchived: "está archivada",
  conversationTitle: (name: string) => `${name} · automatización`,
  conversationOrigin: (name: string) => `la automatización «${name}»`,

  inputNotObject: 'La entrada debe ser un objeto JSON, por ejemplo {} o { "proyecto": "ACME" }.',
  inputReserved: "La clave «event» está reservada: recibe lo que aporta el desencadenante.",
  inputUnreadable: "JSON ilegible: revise las comillas y las comas.",
  scriptCreated: "Script creado",
  modified: "Automatización modificada",
  created: "Automatización creada",
  editTitle: (name: string) => `Modificar «${name}»`,
  newTitle: "Nueva automatización",
  formDescription: "Una acción que se ejecuta sin usted, mientras Alfred está abierto.",
  cancel: "Cancelar",
  save: "Guardar",
  name: "Nombre",
  namePlaceholder: "Recordatorio de impagos",
  action: "Acción",
  stepsOption: "Pasos, en orden",
  stepsDescription: "Funciones y capacidades de Alfred. Un agente solo arranca si un script lo pide con «launch».",
  scriptOption: "Script",
  scriptDescription: "Una función que encadena las demás con su propia lógica (Python o TypeScript).",
  step: (index: number) => `Paso ${index}`,
  function: "Función",
  noFunction: "Ninguna función en el espacio de trabajo: pida una al agente.",
  account: "Cuenta",
  accountDescription: "Se pasa a la función en input.instance.",
  noAccount: "Ninguna (cuenta por defecto)",
  input: "Entrada (JSON)",
  inputFirstDescription:
    'Objeto que se pasa a la función. Un valor "$event.body.id" se sustituye por el dato del desencadenante.',
  inputNextDescription:
    'Un valor "$prev.total" (paso anterior), "$steps.1.items" o "$event.body.id" se sustituye por el valor leído.',
  when: "Ejecutar solo si",
  whenFirstPlaceholder: "$event.body.type == pago",
  whenNextPlaceholder: "$prev.total > 0",
  whenDescription:
    "Una comparación: == != > >= < <= contient (contiene) existe (existe) vide (vacío) non-vide (no vacío). Vacío: siempre.",
  stopIf: "Detener después si",
  stopIfPlaceholder: "$prev.restante == 0",
  continueOnError: "Continuar si falla",
  removeStep: (index: number) => `Retirar el paso ${index}`,
  addStep: "Añadir un paso",
  script: "Script",
  scriptSelectDescription:
    "Una función del espacio de trabajo. Recibe input.event y llama a las demás mediante functions.call.",
  newPythonScript: "Nuevo script Python",
  newTypeScriptScript: "Nuevo script TypeScript",
  scriptNotOpened: "El script no se ha abierto",
  openScript: "Abrir el script",
  instruction: "Instrucción",
  convertDraft: (name: string, id: string) =>
    `La automatización «${name}» (id: ${id}) lanza un agente directamente. Conviértela en un script sin cambiar su id.`,
  askAlfred: "Preguntar a Alfred",
  alfredNotOpened: "Alfred no se ha abierto",
  minutesUnit: "minutos",
  maxDurationExisting:
    "Incluida la espera de su turno. Pasado ese tiempo, el mensaje sale de la cola o se detiene el turno, y la ejecución cuenta como un error.",
  maxDurationNew: "Pasado ese tiempo, la conversación se detiene y la ejecución cuenta como un error.",
  newConversationOption: "Una conversación nueva en cada ejecución",
  existingConversationOption: "Una conversación existente",
  choose: "Elegir…",
  loading: "Cargando…",
  targetDescription:
    "Una conversación existente: la pasada usa su modo. «Preguntar siempre» no sirve, porque nadie responde.",
  trigger: "Desencadenante",
  cronOption: "Planificación",
  cronDescription: "A horas fijas, en hora local.",
  webhookOption: "Llamada HTTP local",
  webhookDescription: "Un servicio (webhook) u otro programa llama a su dirección local, con su secreto.",
  scriptTriggerOption: "Script",
  scriptTriggerDescription:
    "Una página, una función o un script del espacio de trabajo la ejecuta mediante automations.trigger.",
  stateOption: "Cambia un estado",
  stateDescription:
    "Cuando cambia un dato de un servicio (un ticket nuevo, una CI que pasa a rojo). Activa, mantiene ese dato actualizado, incluso sin ninguna página abierta.",
  continuousOption: "En continuo",
  continuousDescription:
    "Mientras Alfred está abierto, vuelve a empezar en cuanto termina. Para escuchar un servicio que mantiene la conexión abierta.",
  state: "Estado",
  noState: "Ningún módulo declara un estado: un módulo de servicio los declara (pídaselo al agente).",
  parameter: (name: string) => `Parámetro ${name}`,
  parameterDescription: "Vacío: el estado sin este parámetro.",
  cron: "Planificación (cron)",
  cronHelp:
    "Minuto, hora, día, mes, día de la semana. 0 8 * * 1-5: a las 8:00 de lunes a viernes. */15 * * * *: cada cuarto de hora.",
  enabledOnSave: "Activa en cuanto se guarde",
  enabledDescription: "Si no, espera en pausa: la activa desde su fila.",
  // Étapes capacité et agent (A-21, A-22).
  stepCapabilityLabel: (capability: string) => `capacidad ${capability}`,
  stepAgentLabel: (agent: string) => `agente ${agent}`,
  stepPageAgentLabel: (page: string) => `agente de la página ${page}`,
  stepData: "Datos de la automatización",
  stepKind: "Qué lanza el paso",
  stepKindFunction: "Una función",
  stepKindCapability: "Una capacidad de Alfred",
  capability: "Capacidad",
  capabilityDescription: "Un servicio de Alfred, sin escribir un script.",
  capabilities: {
    "ai.decide": {
      label: "Decidir sí o no (ai.decide)",
      description:
        "Sí o no sobre un texto, en local. Devuelve answer (verdadero o falso) y probability: el paso siguiente comprueba «$prev.answer == true».",
      example: `{\n  "text": "$prev.sujet",\n  "question": "¿Es importante este correo?"\n}`,
    },
    "ai.oneShot": {
      label: "Preguntar al modelo (ai.oneShot)",
      description:
        "Una respuesta del modelo de las páginas, conforme al esquema JSON dado: resumir, extraer, clasificar.",
      example: `{\n  "instruction": "Resume este correo en una frase.",\n  "context": "$prev",\n  "schema": { "type": "object", "properties": { "resume": { "type": "string" } } }\n}`,
    },
    "shell.notify": {
      label: "Notificar (shell.notify)",
      description: "Una notificación de Alfred, y del sistema cuando Alfred está oculto.",
      example: `{\n  "title": "Correo importante",\n  "description": "$prev.sujet",\n  "tone": "info"\n}`,
    },
  },
  stepAgentDescription:
    "Alfred, uno de sus agentes o el agente de una página. Nadie mira: mismos límites que una acción Agente.",
  stepAskLabel: "pregunta al usuario",
  stepKindAsk: "Una pregunta al usuario",
  askQuestion: "Pregunta",
  askQuestionPlaceholder: "¿Creo el ticket de Jira para este correo?",
  askQuestionDescription:
    "Se muestra en la pastilla, en 120 caracteres como máximo. «$prev.asunto» solo se sustituye por el valor leído.",
  askChoices: "Opciones, una por línea",
  askChoicesDescription:
    "De 1 a 4 opciones de 20 caracteres como máximo (2 con un contenido que mostrar). El paso devuelve { answer, choice }: el paso siguiente comprueba «$prev.choice == 1».",
  askShowLabel: "Título del contenido que mostrar",
  askShowBody: "Contenido que mostrar",
  askShowDescription:
    "Opcional. «Muéstramelo» lo abre en grande: un borrador, un resumen. «$prev.borrador» solo se sustituye por el valor leído.",
  askMinutes: "Espera máxima",
  askMinutesDescription: "Sin respuesta en este plazo, la ejecución se detiene y el Historial lo indica.",
  supervisionLegend: "Agente responsable",
  owner: "Responsable",
  ownerDescription:
    "Relanza y corrige esta automatización. Por defecto: el agente de la fuente de la agenda o el autor de su script; si no, Alfred.",
  agentsLoading: "Cargando agentes…",
  exceptions: (agent: string) => `Confiar las excepciones a ${agent}`,
  exceptionsDescription:
    "Un fallo, o la condición de abajo, lanza al agente con el informe. Una ejecución normal no lanza nada.",
  exceptionIf: "También excepción si",
  exceptionIfPlaceholder: "$steps.1.confidence < 0.7",
  exceptionIfDescription: "Una comparación leída tras la ejecución: por ejemplo, una decisión poco segura.",
  review: "Revisión por el agente",
  reviewOptions: { never: "Nunca", daily: "Cada día", weekly: "Cada semana" },
  reviewDescription:
    "A las 8:30 (los lunes si es semanal), el agente relee los informes. Puede aplicar una corrección; la versión anterior queda en el registro.",
  notifyWhenActing: "Avisarme cuando actúe",
  notifyWhenActingDescription: "Una notificación en cada ejecución que llega hasta el final. Un fallo avisa siempre.",
  supervision: {
    stoppedTitle: (n: number) => (n === 1 ? "1 automatización detenida" : `${n} automatizaciones detenidas`),
    stoppedDescription: (names: string, n: number) =>
      n === 1
        ? `Lanzaba un agente directamente: ${names}. No se borra nada. Alfred puede convertirla en un script.`
        : `Lanzaban un agente directamente: ${names}. No se borra nada. Alfred puede convertirlas en scripts.`,
    handToAlfred: "Encargar a Alfred",
    handDraft: (names: string) =>
      `Estas automatizaciones lanzan un agente directamente: ${names}. Conviértelas en scripts sin cambiar sus id.`,
    reportTitle: (name: string) => `Ejecución de «${name}»`,
    resumeFailed: "No se pudo retomar esta ejecución",
    resumeWith: (agent: string) => `Retomar con ${agent}`,
    resumeWithAgent: "Retomar con un agente",
    failedTitle: (name: string) => `«${name}» ha fallado`,
    actedTitle: (name: string) => `«${name}» ha actuado`,
    recoveredTitle: (name: string) => `«${name}» vuelve a funcionar`,
    stuckTitle: (name: string, since: string) => `«${name}» no se ha hecho desde ${since}`,
    open: "Abrir",
  },
};

import type { automations as reference } from "../fr/automations";

/** Libellés de la rubrique `automations` en espagnol. Mêmes clés et arguments que `../fr/automations.ts`. */
export const automations: typeof reference = {
  triggerCron: (cron: string) => `Planificación ${cron}`,
  triggerWebhook: "Llamada HTTP local",
  triggerScript: "Script",
  triggerState: (state: string, params: string) => `Cuando cambia ${state}${params ? ` (${params})` : ""}`,
  actionFunction: (name: string) => `función ${name}`,
  actionSteps: (count: number, functions: string) => `${count} pasos: ${functions}`,
  actionScript: (name: string) => `script ${name}`,
  actionPageAgent: (page: string, existing: boolean, minutes: number) =>
    `agente de la página ${page}${existing ? " en una conversación existente" : ""}, ${minutes} min como máximo`,
  validationInPage: (page: string, what: string) => `con el agente de la página ${page}, ${what}`,
  notSecretModel: (model: string) => `${model} no es un modelo secreto.`,
  pageDocument: "Documento de la página",
  pageDocumentText: (title: string, id: string) =>
    `Esta conversación trata del documento «${title}» de la página (identificador: ${id}).`,
  agentOf: "Qué agente",
  spaceAgentOption: "El agente de Alfred",
  spaceAgentDescription: "Llama a las funciones del espacio y escribe en la carpeta de la automatización.",
  pageAgentOption: "El agente de una página",
  pageAgentDescription:
    "El de la página elegida, configurado como ella: su modelo, sus funciones, su carpeta y las skills de su módulo.",
  page: "Página",
  pageSelectDescription:
    "Las páginas que tienen un agente. Una página que coloca sus propias conversaciones aparece tras abrirla por primera vez.",
  noAgentPage: "Ninguna página con agente en el espacio.",
  document: "Documento",
  noDocument: "Ningún documento",
  documentDescription:
    "Los documentos de la página que ya tienen una conversación. Cada ejecución trata de él y se guarda con él en la página.",
  newPageConversationDescription: "Cada ejecución abre una conversación de la página, que aparece en su lista.",
  targetPageDescription:
    "Una conversación de esta página, en modo «Solo en su carpeta». Cambiar de conversación vuelve a dejar la automatización pendiente de validación.",
  actionAgent: (existing: boolean, minutes: number) =>
    `agente${existing ? " en una conversación existente" : ""}, ${minutes} min como máximo`,

  functionMissingRuns: "Función no encontrada: las ejecuciones fallarán.",
  onEachCall: "En cada llamada a su dirección",
  functionMissingCalls: "Función no encontrada: las llamadas fallarán.",
  lastCallFailed: "La última llamada ha fallado: consulte el historial.",
  badge: {
    invalid: "Por corregir",
    toValidate: "Por validar",
    running: "En curso",
    failed: "Con error",
    paused: "En pausa",
    active: "Activa",
  },
  validationMessageInConversation: (title: string) => `un mensaje en la conversación «${title}»`,
  validationNewConversation: "una conversación nueva con el agente",
  validationAgent: (what: string, minutes: number, instruction: string) =>
    `${what} (${minutes} min como máximo), instrucción: «${instruction}»`,
  validationScript: (name: string) => `el script ${name}, en su estado actual`,
  validationIf: (condition: string) => ` si ${condition}`,
  validationMessage: (trigger: string, what: string) => `${trigger}: ejecutará ${what}, sin preguntarle.`,

  title: "Automatizaciones",
  notRead: (error: string) => `No se han podido leer las automatizaciones. ${error}`,
  sectionDescription: "Lo que el módulo ejecuta por sí solo, mientras Alfred está abierto.",
  followInActivity: "Seguir en Actividad",
  running: "en curso",
  failedAt: (when: string) => `error a las ${when}`,
  succeededAt: (when: string) => `correcta a las ${when}`,
  neverRun: "nunca ejecutada",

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
  stepsDescription:
    "Funciones y capacidades de Alfred, y luego un agente si hace falta. La salida de un paso alimenta el siguiente, con condiciones simples.",
  scriptOption: "Script",
  scriptDescription:
    "Una función que encadena las demás con su propia lógica (Python o TypeScript). Su código forma parte de su aprobación.",
  agentOption: "Agente",
  agentDescription: "Una conversación sin supervisión, con el agente de Alfred o el de una página.",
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
  instructionPlaceholder:
    "Revisa las facturas impagadas de más de 30 días y envía un recordatorio a cada cliente con su función de envío.",
  instructionDescription:
    "El agente recibe también los datos del desencadenante. Nadie mira: llama a las funciones del espacio de trabajo y escribe en su carpeta, nada más, y no hace preguntas.",
  maxDuration: "Duración máxima",
  minutesUnit: "minutos",
  maxDurationExisting:
    "Incluida la espera de su turno. Pasado ese tiempo, el mensaje sale de la cola o se detiene el turno, y la ejecución cuenta como un error.",
  maxDurationNew: "Pasado ese tiempo, la conversación se detiene y la ejecución cuenta como un error.",
  conversation: "Conversación",
  newConversationOption: "Una conversación nueva en cada ejecución",
  newConversationDescription: "Cada ejecución abre su conversación, en la carpeta de la automatización.",
  existingConversationOption: "Una conversación existente",
  existingConversationDescription:
    "Cada ejecución le añade la instrucción, marcada «Desde la automatización». Si el agente está trabajando en ella, el mensaje espera su turno.",
  targetConversation: "Conversación de destino",
  choose: "Elegir…",
  loading: "Cargando…",
  notOnlyFolder: (title: string) => `${title} (modo: no solo su carpeta)`,
  targetDescription:
    "Solo una conversación en modo «Solo en su carpeta». Cambiar de conversación vuelve a dejar la automatización pendiente de validación.",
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
  validationStepAgent: (minutes: number, instruction: string) =>
    ` (${minutes} min como máximo, instrucción: «${instruction}»)`,
  stepData: "Datos de la automatización",
  stepKind: "Qué lanza el paso",
  stepKindFunction: "Una función",
  stepKindCapability: "Una capacidad de Alfred",
  stepKindAgent: "Un agente",
  stepKindAgentLast: "Un agente solo se lanza en el último paso.",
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
  stepAgent: "Agente",
  stepAgentDescription:
    "Alfred, uno de sus agentes aprobados o el agente de una página. Nadie mira: mismos límites que una acción Agente.",
  stepPageAgentOption: (page: string) => `Agente de la página ${page}`,
  stepInstructionPlaceholder: "Lee este correo y prepara un borrador de respuesta.",
  stepInstructionDescription:
    "El agente también recibe los datos del paso. Llama a las funciones del espacio y escribe en su carpeta, nada más, y no hace preguntas.",
  stepConversationDescription:
    "Una conversación nueva en cada pasada, o una conversación existente de este agente, en modo «Solo en su carpeta».",
  stepAgentData: "Datos para el agente (JSON)",
  stepAgentDataDescription:
    'Se envían como contexto. "$prev.mail" o "$steps.1.items" se sustituye por el valor leído. Vacío: la salida del paso anterior.',
};

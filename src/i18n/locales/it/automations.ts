import type { automations as reference } from "../fr/automations";

/** Libellés de la rubrique `automations` en italien. Mêmes clés et arguments que `../fr/automations.ts`. */
export const automations: typeof reference = {
  triggerCron: (cron: string) => `Pianificazione ${cron}`,
  triggerWebhook: "Chiamata HTTP locale",
  triggerScript: "Script",
  triggerState: (state: string, params: string) => `Quando cambia ${state}${params ? ` (${params})` : ""}`,
  actionFunction: (name: string) => `funzione ${name}`,
  actionSteps: (count: number, functions: string) => `${count} passaggi: ${functions}`,
  actionScript: (name: string) => `script ${name}`,
  actionPageAgent: (page: string, existing: boolean, minutes: number) =>
    `agente della pagina ${page}${existing ? " in una conversazione esistente" : ""}, ${minutes} min al massimo`,
  validationInPage: (page: string, what: string) => `con l’agente della pagina ${page}, ${what}`,
  notSecretModel: (model: string) => `${model} non è un modello segreto.`,
  pageDocument: "Documento della pagina",
  pageDocumentText: (title: string, id: string) =>
    `Questa conversazione riguarda il documento «${title}» della pagina (identificativo: ${id}).`,
  agentOf: "Quale agente",
  spaceAgentOption: "L’agente di Alfred",
  spaceAgentDescription: "Chiama le funzioni dello spazio e scrive nella cartella dell’automazione.",
  pageAgentOption: "L’agente di una pagina",
  pageAgentDescription:
    "Quello della pagina scelta, impostato come lei: il suo modello, le sue funzioni, la sua cartella e le skill del suo modulo.",
  page: "Pagina",
  pageSelectDescription:
    "Le pagine che hanno un agente. Una pagina che colloca da sé le sue conversazioni compare dopo la prima apertura.",
  noAgentPage: "Nessuna pagina con un agente nello spazio.",
  document: "Documento",
  noDocument: "Nessun documento",
  documentDescription:
    "I documenti della pagina che hanno già una conversazione. Ogni esecuzione lo riguarda e viene archiviata con lui nella pagina.",
  newPageConversationDescription: "Ogni esecuzione apre una conversazione della pagina, presente nel suo elenco.",
  targetPageDescription:
    "Una conversazione di questa pagina, in modalità «Solo nella sua cartella». Cambiare conversazione rimette l’automazione in attesa di convalida.",
  actionAgent: (existing: boolean, minutes: number) =>
    `agente${existing ? " in una conversazione esistente" : ""}, ${minutes} min al massimo`,

  functionMissingRuns: "Funzione non trovata: le esecuzioni non riusciranno.",
  onEachCall: "A ogni chiamata del suo indirizzo",
  functionMissingCalls: "Funzione non trovata: le chiamate non riusciranno.",
  lastCallFailed: "L’ultima chiamata non è riuscita: vedi la cronologia.",
  badge: {
    invalid: "Da correggere",
    toValidate: "Da convalidare",
    running: "In corso",
    failed: "Non riuscita",
    paused: "In pausa",
    active: "Attiva",
  },
  validationMessageInConversation: (title: string) => `un messaggio nella conversazione «${title}»`,
  validationNewConversation: "una nuova conversazione con l’agente",
  validationAgent: (what: string, minutes: number, instruction: string) =>
    `${what} (${minutes} min al massimo), istruzione: «${instruction}»`,
  validationScript: (name: string) => `lo script ${name}, nel suo stato attuale`,
  validationIf: (condition: string) => ` se ${condition}`,
  validationMessage: (trigger: string, what: string) => `${trigger}: avvierà ${what}, senza chiedertelo.`,

  title: "Automazioni",
  notRead: (error: string) => `Non è stato possibile leggere le automazioni. ${error}`,
  sectionDescription: "Ciò che il modulo avvia da solo, finché Alfred è aperto.",
  followInActivity: "Segui in Attività",
  running: "in corso",
  failedAt: (when: string) => `non riuscita alle ${when}`,
  succeededAt: (when: string) => `riuscita alle ${when}`,
  neverRun: "mai avviata",

  triggerData: "Dati dell’attivatore",
  marker: (name: string) => `Dall’automazione «${name}»`,
  runImpossible: (title: string, why: string) => `Esecuzione impossibile: la conversazione «${title}» ${why}.`,
  conversationDeleted: "è stata eliminata",
  conversationArchived: "è archiviata",
  conversationTitle: (name: string) => `${name} · automazione`,
  conversationOrigin: (name: string) => `l’automazione «${name}»`,

  inputNotObject: 'L’input deve essere un oggetto JSON, per esempio {} o { "progetto": "ACME" }.',
  inputReserved: "La chiave «event» è riservata: riceve ciò che porta l’attivatore.",
  inputUnreadable: "JSON illeggibile: controlla le virgolette e le virgole.",
  scriptCreated: "Script creato",
  modified: "Automazione modificata",
  created: "Automazione creata",
  editTitle: (name: string) => `Modifica «${name}»`,
  newTitle: "Nuova automazione",
  formDescription: "Un’azione avviata senza di te, finché Alfred è aperto.",
  cancel: "Annulla",
  save: "Salva",
  name: "Nome",
  namePlaceholder: "Solleciti dei pagamenti arretrati",
  action: "Azione",
  stepsOption: "Passaggi, in ordine",
  stepsDescription:
    "Funzioni e capacità di Alfred, poi un agente se serve. L’output di un passaggio alimenta il successivo, con condizioni semplici.",
  scriptOption: "Script",
  scriptDescription:
    "Una funzione che concatena le altre con la propria logica (Python o TypeScript). Il suo codice fa parte del tuo consenso.",
  agentOption: "Agente",
  agentDescription: "Una conversazione senza supervisione, con l’agente di Alfred o quello di una pagina.",
  step: (index: number) => `Passaggio ${index}`,
  function: "Funzione",
  noFunction: "Nessuna funzione nello spazio: chiedine una all’agente.",
  account: "Account",
  accountDescription: "Passato alla funzione in input.instance.",
  noAccount: "Nessuno (account predefinito)",
  input: "Input (JSON)",
  inputFirstDescription:
    'Oggetto passato alla funzione. Un valore "$event.body.id" viene sostituito dal dato dell’attivatore.',
  inputNextDescription:
    'Un valore "$prev.total" (passaggio precedente), "$steps.1.items" o "$event.body.id" viene sostituito dal valore letto.',
  when: "Avvia solo se",
  whenFirstPlaceholder: "$event.body.type == pagamento",
  whenNextPlaceholder: "$prev.total > 0",
  whenDescription:
    "Un confronto: == != > >= < <= contient (contiene) existe (esiste) vide (vuoto) non-vide (non vuoto). Vuoto: sempre.",
  stopIf: "Poi fermati se",
  stopIfPlaceholder: "$prev.restante == 0",
  continueOnError: "Continua se non riesce",
  removeStep: (index: number) => `Rimuovi il passaggio ${index}`,
  addStep: "Aggiungi un passaggio",
  script: "Script",
  scriptSelectDescription: "Una funzione dello spazio. Riceve input.event e chiama le altre tramite functions.call.",
  newPythonScript: "Nuovo script Python",
  newTypeScriptScript: "Nuovo script TypeScript",
  scriptNotOpened: "Lo script non si è aperto",
  openScript: "Apri lo script",
  instruction: "Istruzione",
  instructionPlaceholder:
    "Rileggi le fatture non pagate da più di 30 giorni e sollecita ogni cliente con la sua funzione di invio.",
  instructionDescription:
    "L’agente riceve anche i dati dell’attivatore. Nessuno guarda: chiama le funzioni dello spazio e scrive nella sua cartella, nient’altro, e non fa domande.",
  maxDuration: "Durata massima",
  minutesUnit: "minuti",
  maxDurationExisting:
    "Compresa l’attesa del suo turno. Oltre, il messaggio esce dalla coda o il turno viene fermato, e l’esecuzione conta come non riuscita.",
  maxDurationNew: "Oltre, la conversazione viene fermata e l’esecuzione conta come non riuscita.",
  conversation: "Conversazione",
  newConversationOption: "Una nuova conversazione a ogni esecuzione",
  newConversationDescription: "Ogni esecuzione apre la sua conversazione, nella cartella dell’automazione.",
  existingConversationOption: "Una conversazione esistente",
  existingConversationDescription:
    "Ogni esecuzione vi aggiunge l’istruzione, segnata «Dall’automazione». Se l’agente ci sta lavorando, il messaggio attende il suo turno.",
  targetConversation: "Conversazione di destinazione",
  choose: "Scegli…",
  loading: "Caricamento…",
  notOnlyFolder: (title: string) => `${title} (modalità: non solo la sua cartella)`,
  targetDescription:
    "Solo una conversazione in modalità «Solo nella sua cartella». Cambiare conversazione rimette l’automazione in attesa di convalida.",
  trigger: "Attivatore",
  cronOption: "Pianificazione",
  cronDescription: "A orari fissi, nell’ora locale.",
  webhookOption: "Chiamata HTTP locale",
  webhookDescription: "Un servizio (webhook) o un altro programma chiama il suo indirizzo locale, con il suo segreto.",
  scriptTriggerOption: "Script",
  scriptTriggerDescription: "Una pagina, una funzione o uno script dello spazio la avvia tramite automations.trigger.",
  stateOption: "Uno stato cambia",
  stateDescription:
    "Quando un dato di un servizio cambia (un nuovo ticket, una CI che diventa rossa). Attiva, mantiene questo dato aggiornato, anche senza pagine aperte.",
  state: "Stato",
  noState: "Nessun modulo dichiara uno stato: un modulo di servizio ne dichiara (chiedilo all’agente).",
  parameter: (name: string) => `Parametro ${name}`,
  parameterDescription: "Vuoto: lo stato senza questo parametro.",
  cron: "Pianificazione (cron)",
  cronHelp:
    "Minuto, ora, giorno, mese, giorno della settimana. 0 8 * * 1-5: alle 8:00 dal lunedì al venerdì. */15 * * * *: ogni quarto d’ora.",
  enabledOnSave: "Attiva appena salvata",
  enabledDescription: "Altrimenti, resta in pausa: la attivi dalla sua riga.",
  // Étapes capacité et agent (A-21, A-22).
  stepCapabilityLabel: (capability: string) => `capacità ${capability}`,
  stepAgentLabel: (agent: string) => `agente ${agent}`,
  stepPageAgentLabel: (page: string) => `agente della pagina ${page}`,
  validationStepAgent: (minutes: number, instruction: string) =>
    ` (${minutes} min al massimo, istruzione: «${instruction}»)`,
  stepData: "Dati dell’automazione",
  stepKind: "Cosa avvia il passaggio",
  stepKindFunction: "Una funzione",
  stepKindCapability: "Una capacità di Alfred",
  stepKindAgent: "Un agente",
  stepKindAgentLast: "Un agente si avvia solo all’ultimo passaggio.",
  capability: "Capacità",
  capabilityDescription: "Un servizio di Alfred, senza scrivere uno script.",
  capabilities: {
    "ai.decide": {
      label: "Decidere sì o no (ai.decide)",
      description:
        "Sì o no su un testo, in locale. Restituisce answer (vero o falso) e probability: il passaggio successivo verifica «$prev.answer == true».",
      example: `{\n  "text": "$prev.sujet",\n  "question": "Questa email è importante?"\n}`,
    },
    "ai.oneShot": {
      label: "Chiedere al modello (ai.oneShot)",
      description:
        "Una risposta del modello delle pagine, conforme allo schema JSON indicato: riassumere, estrarre, classificare.",
      example: `{\n  "instruction": "Riassumi questa email in una frase.",\n  "context": "$prev",\n  "schema": { "type": "object", "properties": { "resume": { "type": "string" } } }\n}`,
    },
    "shell.notify": {
      label: "Notificare (shell.notify)",
      description: "Una notifica di Alfred, e del sistema quando Alfred è nascosto.",
      example: `{\n  "title": "Email importante",\n  "description": "$prev.sujet",\n  "tone": "info"\n}`,
    },
  },
  stepAgent: "Agente",
  stepAgentDescription:
    "Alfred, uno dei vostri agenti approvati o l’agente di una pagina. Nessuno guarda: stessi limiti di un’azione Agente.",
  stepPageAgentOption: (page: string) => `Agente della pagina ${page}`,
  stepInstructionPlaceholder: "Leggi questa email e prepara una bozza di risposta.",
  stepInstructionDescription:
    "L’agente riceve anche i dati del passaggio. Chiama le funzioni dello spazio e scrive nella sua cartella, nient’altro, e non fa domande.",
  stepConversationDescription:
    "Una nuova conversazione a ogni esecuzione, o una conversazione esistente di questo agente, in modalità «Solo nella sua cartella».",
  stepAgentData: "Dati per l’agente (JSON)",
  stepAgentDataDescription:
    'Vengono passati come contesto. "$prev.mail" o "$steps.1.items" è sostituito dal valore letto. Vuoto: l’output del passaggio precedente.',
};

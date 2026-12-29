import type { automations as reference } from "../fr/automations";

/** Libellés de la rubrique `automations` en italien. Mêmes clés et arguments que `../fr/automations.ts`. */
export const automations: typeof reference = {
  triggerCron: (cron: string) => `Pianificazione ${cron}`,
  triggerDaily: (time: string) => `Ogni giorno alle ${time}`,
  triggerDays: (days: string, time: string) => `${days} alle ${time}`,
  triggerWebhook: "Chiamata HTTP locale",
  triggerScript: "Script",
  triggerContinuous: "In continuo",
  /** « 14:02 », ou le jour et l’heure. */
  listeningSince: (at: string) => `In ascolto da ${at}`,
  triggerState: (state: string, params: string) => `Quando cambia ${state}${params ? ` (${params})` : ""}`,
  timed: {
    once: (at: string) => `Una volta, ${at}`,
    onChange: "Quando un appuntamento cambia",
    rule: (minutes: number, offset: string, end: boolean, meeting: boolean, one: boolean) => {
      const what = one
        ? meeting
          ? "della riunione"
          : "dell’appuntamento"
        : meeting
          ? "di ogni riunione"
          : "di ogni appuntamento";
      if (minutes === 0) return `${end ? "Alla fine" : "All’inizio"} ${what}`;
      return `${offset} ${minutes < 0 ? "prima" : "dopo"} ${end ? "della fine" : "dell’inizio"} ${what}`;
    },
    next: (at: string, side: "before" | "after" | "at", title: string) =>
      `Prossima: ${at}, ${side === "before" ? "prima di " : side === "after" ? "dopo " : ""}«${title}»`,
    finished: {
      ok: (at: string) => `Fatta il ${at}`,
      error: (at: string) => `Non riuscita il ${at}`,
      stopped: (at: string) => `Fermata il ${at}`,
      dropped: (at: string) => `Abbandonata il ${at}`,
      cancelled: (at: string) => `Appuntamento annullato, il ${at}`,
      running: (at: string) => `Avviata il ${at}`,
    },
    done: "Fatta",
    group: "Fatte",
    upcoming: "Promemoria e agenda",
    onceOption: "Una sola volta",
    onceDescription: "In una data e un’ora precise.",
    calendarOption: "Secondo l’agenda",
    calendarDescription: "Prima o dopo un appuntamento, o quando cambia.",
    onceAt: "Data e ora",
    source: "Fonte dell’agenda",
    sourceDescription: "Lo script di un agente che legge gli appuntamenti. Chiedilo all’agente che gestisce l’agenda.",
    noSource: "Nessuno script di agente. Chiedi all’agente che gestisce l’agenda di scriverne uno.",
    on: "Parte",
    onTime: "Prima o dopo un appuntamento",
    minutes: "Minuti",
    side: "Prima o dopo",
    before: "Prima",
    after: "Dopo",
    anchor: "Rispetto a",
    start: "L’inizio",
    end: "La fine",
    title: "Titolo che contiene",
    withGuests: "Solo con invitati",
    allDay: "Anche le giornate intere",
  },
  actionFunction: (name: string) => `funzione ${name}`,
  actionSteps: (count: number, functions: string) => `${count} passaggi: ${functions}`,
  actionScript: (name: string) => `script ${name}`,
  actionPageAgent: (page: string, existing: boolean, minutes: number) =>
    `agente della pagina ${page}${existing ? " in una conversazione esistente" : ""}, ${minutes} min al massimo`,
  notSecretModel: (model: string) => `${model} non è un modello segreto.`,
  pageDocument: "Documento della pagina",
  pageDocumentText: (title: string, id: string) =>
    `Questa conversazione riguarda il documento «${title}» della pagina (identificativo: ${id}).`,
  actionAgent: (existing: boolean, minutes: number) =>
    `agente${existing ? " in una conversazione esistente" : ""}, ${minutes} min al massimo`,

  functionMissingRuns: "Funzione non trovata: le esecuzioni non riusciranno.",
  onEachCall: "A ogni chiamata del suo indirizzo",
  functionMissingCalls: "Funzione non trovata: le chiamate non riusciranno.",
  lastCallFailed: "L’ultima chiamata non è riuscita: vedi la cronologia.",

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
  stepsDescription: "Funzioni e capacità di Alfred. Un agente parte solo se uno script lo chiede con «launch».",
  scriptOption: "Script",
  scriptDescription: "Una funzione che concatena le altre con la propria logica (Python o TypeScript).",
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
  convertDraft: (name: string, id: string) =>
    `L’automazione «${name}» (id: ${id}) avvia direttamente un agente. Convertila in uno script senza cambiare il suo id.`,
  askAlfred: "Chiedi ad Alfred",
  alfredNotOpened: "Alfred non si è aperto",
  minutesUnit: "minuti",
  maxDurationExisting:
    "Compresa l’attesa del suo turno. Oltre, il messaggio esce dalla coda o il turno viene fermato, e l’esecuzione conta come non riuscita.",
  maxDurationNew: "Oltre, la conversazione viene fermata e l’esecuzione conta come non riuscita.",
  newConversationOption: "Una nuova conversazione a ogni esecuzione",
  existingConversationOption: "Una conversazione esistente",
  choose: "Scegli…",
  loading: "Caricamento…",
  targetDescription:
    "Una conversazione esistente: l’esecuzione usa la sua modalità. «Chiedere sempre» non va bene, perché nessuno risponde.",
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
  continuousOption: "In continuo",
  continuousDescription:
    "Finché Alfred è aperto, riparte appena finisce. Per ascoltare un servizio che tiene aperta la connessione.",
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
  stepData: "Dati dell’automazione",
  stepKind: "Cosa avvia il passaggio",
  stepKindFunction: "Una funzione",
  stepKindCapability: "Una capacità di Alfred",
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
  stepAgentDescription:
    "Alfred, uno dei vostri agenti o l’agente di una pagina. Nessuno guarda: stessi limiti di un’azione Agente.",
  stepAskLabel: "domanda all’utente",
  stepKindAsk: "Una domanda all’utente",
  askQuestion: "Domanda",
  askQuestionPlaceholder: "Creo il ticket Jira per questa email?",
  askQuestionDescription:
    "Compare nella pastiglia, in al massimo 120 caratteri. «$prev.oggetto» da solo viene sostituito dal valore letto.",
  askChoices: "Scelte, una per riga",
  askChoicesDescription:
    "Da 1 a 4 scelte di al massimo 20 caratteri (2 con un contenuto da mostrare). Il passaggio restituisce { answer, choice }: il passaggio successivo verifica «$prev.choice == 1».",
  askShowLabel: "Titolo del contenuto da mostrare",
  askShowBody: "Contenuto da mostrare",
  askShowDescription:
    "Facoltativo. «Mostramelo» lo apre in grande: una bozza, un riassunto. «$prev.bozza» da solo viene sostituito dal valore letto.",
  askMinutes: "Attesa massima",
  askMinutesDescription: "Senza risposta entro questo tempo, l’esecuzione si ferma e la Cronologia lo indica.",
  supervisionLegend: "Agente responsabile",
  owner: "Responsabile",
  ownerDescription:
    "Rilancia e corregge questa automazione. Predefinito: l’agente della fonte dell’agenda o l’autore del suo script, altrimenti Alfred.",
  agentsLoading: "Caricamento degli agenti…",
  exceptions: (agent: string) => `Affida le eccezioni a ${agent}`,
  exceptionsDescription:
    "Un errore, o la condizione qui sotto, avvia l’agente con il resoconto. Un’esecuzione normale non avvia nulla.",
  exceptionIf: "Eccezione anche se",
  exceptionIfPlaceholder: "$steps.1.confidence < 0.7",
  exceptionIfDescription: "Un confronto letto dopo l’esecuzione: per esempio, una decisione poco sicura.",
  review: "Revisione dell’agente",
  reviewOptions: { never: "Mai", daily: "Ogni giorno", weekly: "Ogni settimana" },
  reviewDescription:
    "Alle 8:30 (il lunedì se settimanale), l’agente rilegge i resoconti. Può applicare una correzione; la versione precedente resta nel registro.",
  notifyWhenActing: "Avvisami quando agisce",
  notifyWhenActingDescription: "Una notifica a ogni esecuzione che arriva fino in fondo. Un errore avvisa sempre.",
  supervision: {
    stoppedTitle: (n: number) => (n === 1 ? "1 automazione fermata" : `${n} automazioni fermate`),
    stoppedDescription: (names: string, n: number) =>
      n === 1
        ? `Avviava direttamente un agente: ${names}. Non viene cancellato nulla. Alfred può convertirla in uno script.`
        : `Avviavano direttamente un agente: ${names}. Non viene cancellato nulla. Alfred può convertirle in script.`,
    handToAlfred: "Affida ad Alfred",
    handDraft: (names: string) =>
      `Queste automazioni avviano direttamente un agente: ${names}. Convertile in script senza cambiare i loro id.`,
    reportTitle: (name: string) => `Esecuzione di «${name}»`,
    resumeFailed: "Impossibile riprendere questa esecuzione",
    resumeWith: (agent: string) => `Riprendi con ${agent}`,
    resumeWithAgent: "Riprendi con un agente",
    failedTitle: (name: string) => `«${name}» non è riuscita`,
    actedTitle: (name: string) => `«${name}» ha agito`,
    recoveredTitle: (name: string) => `«${name}» è ripartita`,
    stuckTitle: (name: string, since: string) => `«${name}» non è stata eseguita da ${since}`,
    open: "Apri",
  },
};

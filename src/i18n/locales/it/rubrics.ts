import type { rubrics as reference } from "../fr/rubrics";

/** Rubriche delle Impostazioni in italiano. Stesse chiavi e argomenti di `../fr/rubrics.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const rubrics: typeof reference = {
  groups: {
    you: "Lei",
    space: "Questo spazio di lavoro",
    assistant: "Assistente",
    extensions: "Estensioni",
    advanced: "Avanzate",
  },
  labels: {
    start: "Per iniziare",
    appearance: "Aspetto",
    menu: "Menu a sinistra",
    shortcuts: "Scorciatoie",
    voice: "Voce e dettatura",
    background: "In background",
    spaces: "Spazi di lavoro",
    backups: "Backup",
    transfer: "Esporta e importa",
    activity: "Attività",
    agents: "Agente",
    conversations: "Conversazioni",
    aiModels: "Modelli di IA",
    memory: "Memoria",
    access: "Accesso e privacy",
    modules: "Moduli",
    marketplaces: "Marketplace",
    skills: "Skill",
    accounts: "Account e chiavi",
    history: "Cronologia delle impostazioni",
    modelSource: "Origine dei modelli",
    textEditor: "Editor di testo",
    themes: "Temi personali",
    profile: "Profilo creatore",
    diagnostic: "Diagnostica",
  },
  intros: {
    start: "Alcuni passi perché Alfred lavori per Lei. Può riprendere ciascuno più tardi.",
    appearance: "La lingua, i colori e la dimensione del testo. Tutto si applica subito.",
    menu: "Cosa mostra il menu a sinistra, e in quale ordine.",
    shortcuts: "I tasti che aprono ciò che usa spesso.",
    voice: "Parlare con Alfred invece di scrivere, e ascoltare la sua risposta.",
    background: "Alfred può restare aperto senza la sua finestra: le automazioni e le conversazioni continuano.",
    spaces:
      "Ogni spazio di lavoro è una cartella. Conserva i suoi moduli, le sue pagine e la sua cronologia. Passi dall’uno all’altro quando vuole.",
    backups: "Alfred copia i dati dei Suoi moduli ogni giorno, e prima di ogni modifica importante di un modulo.",
    transfer: "Porti con sé i dati di un modulo in un file, o li riprenda da un file.",
    activity: "Ciò che funziona per Lei, e ciò che richiede un’azione.",
    agents: "L’agente che lavora per Lei, il suo modello e ciò che fa senza chiederLe.",
    conversations:
      "I modelli che danno un titolo alle conversazioni e scrivono le pagine, e le conversazioni archiviate.",
    aiModels: "Alfred usa modelli di IA per cercare, leggere le immagini, ascoltare e parlare. Scelga dove funzionano.",
    memory: "Ciò che Alfred ricorda dei Suoi scambi, e ciò che dimentica.",
    access: "Ciò che i Suoi moduli possono fare, le cartelle che leggono e i modelli riservati.",
    modules:
      "I moduli aggiungono pagine e funzioni a questo spazio di lavoro. Li installi con un clic; Alfred La guida poi nella configurazione.",
    marketplaces: "I cataloghi dove trova moduli e skill.",
    skills: "Le competenze che usano i Suoi agenti e i Suoi moduli.",
    accounts: "Gli account e le chiavi che usano i Suoi moduli. Alfred li prova prima di usarli.",
    history: "Le versioni delle impostazioni di questo spazio di lavoro, salvate nella sua cronologia.",
    modelSource: "Da dove Alfred scarica i modelli di IA che funzionano su questo computer.",
    textEditor: "L’editor che apre una cartella quando lo chiede ad Alfred.",
    themes: "I Suoi temi di colori, conservati in una cartella di questo computer.",
    profile: "Ciò che vede in Alfred: solo le sue pagine, o anche il necessario per creare moduli.",
    diagnostic: "Strumenti per capire un rallentamento.",
  },
  status: {
    spaceOpen: (name: string) => `«${name}» è aperto`,
    noSpace: "Nessuno spazio di lavoro aperto",
    backedUpHere: (when: string) => `Ultimo backup: ${when}, solo su questo computer`,
    backedUpTwice: (when: string) => `Ultimo backup: ${when}, con una copia in un’altra cartella`,
    noBackup: "Ancora nessun backup",
    aiReady: (ready: number, total: number) =>
      `${ready} ${plural(ready, "funzione pronta", "funzioni pronte")} su ${total}`,
    modules: (installed: number, waiting: number) =>
      waiting > 0
        ? `${installed} ${plural(installed, "modulo installato", "moduli installati")}, ${waiting} ${plural(waiting, "richiede", "richiedono")} un’azione`
        : `${installed} ${plural(installed, "modulo installato", "moduli installati")}, tutto pronto`,
    noModule: "Nessun modulo installato",
  },
  start: {
    waiting: "Ciò che richiede un’azione",
    waitingEmpty: "Niente richiede un’azione.",
    readFailed: "Non è stato possibile leggere i moduli",
    loading: "Lettura dello stato di Alfred",
    space: "Scegliere il Suo spazio di lavoro",
    spaceDone: (name: string) => `«${name}» è aperto. Conserva i Suoi moduli, le Sue pagine e la Sua cronologia.`,
    spaceTodo: "Uno spazio di lavoro è una cartella che conserva i Suoi moduli e le Sue pagine.",
    spaceAction: "Vedere gli spazi",
    agent: "Collegare un agente",
    agentTodo: "Installi Claude Code, Codex o OpenCode: l’agente risponde nella pagina Agente.",
    agentDone: (names: string, count: number) =>
      `${names} ${plural(count, "risponde", "rispondono")} nella pagina Agente.`,
    agentAction: "Vedere l’agente",
    ai: "Scegliere dove funziona l’IA",
    aiTodo: "Su questo computer, privato e gratuito, o tramite un servizio online, più potente.",
    aiDoneLocal: "L’IA funziona su questo computer.",
    aiDoneOnline: (host: string) => `L’IA passa da ${host}.`,
    aiAction: "Vedere i modelli",
    module: "Installare un primo modulo",
    moduleTodo: "Un modulo aggiunge pagine e funzioni: un monitoraggio delle attività, le Sue note, le Sue riunioni.",
    moduleDone: (count: number) =>
      `${count} ${plural(count, "modulo installato", "moduli installati")} in questo spazio di lavoro.`,
    moduleAction: "Sfogliare i moduli",
    accounts: "Provare i Suoi account",
    accountsTodo: (count: number) =>
      `${count} ${plural(count, "account non è ancora pronto", "account non sono ancora pronti")}. Alfred prova un account prima di usarlo.`,
    accountsDone: "Tutti i Suoi account sono provati e pronti.",
    accountsAction: "Vedere gli account",
    backups: "Mettere al sicuro i Suoi backup",
    backupsTodo:
      "Alfred copia i Suoi dati ogni giorno su questo computer. Aggiunga una copia su un disco esterno o in una cartella sincronizzata.",
    backupsDone: (folder: string) => `Una copia dei Suoi dati va anche in «${folder}».`,
    backupsAction: "Scegliere una cartella…",
    unreadable: (detail: string) => `Non è stato possibile leggere questo stato: ${detail}`,
  },
  spaces: {
    yours: "I Suoi spazi",
    leave: "Lasciare questo spazio",
    welcome: "Rivedere l’accoglienza",
    welcomeDescription: "La presentazione del primo avvio, per mostrarla a qualcuno.",
    closeNamed: (name: string) => `Chiudere «${name}»`,
  },
  backups: {
    setting: "Impostazione",
    list: (name: string) => `Backup dello spazio «${name}»`,
    toDo: "Da fare",
    copyIn: (folder: string) => `Una copia va anche in «${folder}».`,
    copyNone: "Nessuna cartella scelta. Un disco esterno o una cartella sincronizzata La protegge da un guasto.",
  },
  transfer: {
    title: "Dati di un modulo",
    export: "Esportare i dati di un modulo",
    exportDescription: "Un file con le sue tabelle e i suoi file, per un altro computer o un altro spazio.",
    import: "Importare dati",
    importDescription: "Sostituisce i dati di un modulo con quelli di un file esportato.",
    none: "Nessun modulo in questo spazio di lavoro.",
  },
  ai: {
    place: "Spazio sul computer",
  },
  background: {
    keepOnClose: "Tieni Alfred in background quando chiudo la finestra",
    keepOnCloseDescription:
      "La finestra si nasconde e Alfred continua a lavorare. La sua icona, vicino all’orologio, la riapre; «Esci da Alfred» lo ferma.",
    launchAtLogin: "Apri Alfred all’accesso",
    launchAtLoginDescription: "Alfred si avvia nascosto: compare solo la sua icona, vicino all’orologio.",
    notRead: "Impostazioni del background non lette",
    loginNotRead: "Avvio all’accesso non letto",
  },
  diagnostic: {
    monitor: "Monitor delle prestazioni",
    monitorDescription: "Misura ciò che rallenta la visualizzazione. Si apre anche con Ctrl+K.",
    open: "Aprire",
  },
  modules: {
    installed: "Installati",
    discover: "Da scoprire nei Suoi marketplace",
    discoverEmpty: "I Suoi marketplace non propongono altri moduli.",
    installedEmpty: "Nessun modulo installato da un marketplace.",
    describe: (version: string, marketplace: string) =>
      [version ? `versione ${version}` : "", marketplace ? `marketplace ${marketplace}` : ""]
        .filter(Boolean)
        .join(" · "),
    stepsLeft: (left: number) => `${left} ${plural(left, "passo da finire", "passi da finire")}`,
    resume: "Riprendere la configurazione",
    settings: "Impostazioni del modulo",
    details: (name: string) => `Vedere la scheda di ${name}`,
  },
};

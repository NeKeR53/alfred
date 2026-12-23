import type { rubrics as reference } from "../fr/rubrics";

/** Rubriche delle Impostazioni in italiano. Stesse chiavi e argomenti di `../fr/rubrics.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const rubrics: typeof reference = {
  groups: {
    you: "Lei",
    alfred: "Alfred",
    space: "Questo spazio",
    computer: "Computer",
  },
  labels: {
    start: "Primi passi",
    appearance: "Aspetto",
    menu: "Menu",
    voice: "Voce",
    shortcuts: "Scorciatoie",
    agents: "Agenti",
    models: "Modelli",
    memory: "Memoria",
    automations: "Automazioni",
    modules: "Moduli",
    skills: "Skill",
    accounts: "Account",
    access: "Accesso",
    backups: "Backup",
    spaces: "Spazi di lavoro",
    system: "Sistema",
    workshop: "Officina",
    profile: "Profilo creatore",
  },
  tabs: {
    answer: "Rispondere",
    senses: "Vedere, ascoltare, cercare",
    installed: "Installati",
    discover: "Scoprire",
  },
  back: "Tornare ad Alfred",
  ask: "Chiedere ad Alfred",
  askFailed: "Domanda non inviata",
  modulePages: "Pagine di questo modulo",
  openPage: "Aprire",
  start: {
    waiting: "Ciò che richiede un’azione",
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
    none: "Ancora nessun backup",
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
    waiting: "Da vedere",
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

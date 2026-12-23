import type { rubrics as reference } from "../fr/rubrics";

/** Rubriken der Einstellungen auf Deutsch. Gleiche Schlüssel und Argumente wie `../fr/rubrics.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const rubrics: typeof reference = {
  groups: {
    you: "Sie",
    alfred: "Alfred",
    space: "Dieser Bereich",
    computer: "Computer",
  },
  labels: {
    start: "Erste Schritte",
    appearance: "Darstellung",
    menu: "Menü",
    voice: "Stimme",
    shortcuts: "Tastenkürzel",
    agents: "Agenten",
    models: "Modelle",
    memory: "Gedächtnis",
    automations: "Automatisierungen",
    modules: "Module",
    skills: "Skills",
    accounts: "Konten",
    access: "Zugriff",
    backups: "Sicherungen",
    spaces: "Arbeitsbereiche",
    system: "System",
    workshop: "Werkstatt",
    profile: "Erstellerprofil",
  },
  tabs: {
    answer: "Antworten",
    senses: "Sehen, hören, suchen",
    installed: "Installiert",
    discover: "Entdecken",
  },
  back: "Zurück zu Alfred",
  ask: "Alfred fragen",
  askFailed: "Frage nicht gesendet",
  modulePages: "Seiten dieses Moduls",
  openPage: "Öffnen",
  start: {
    waiting: "Was einen Handgriff braucht",
    readFailed: "Die Module konnten nicht gelesen werden",
    loading: "Alfreds Zustand wird gelesen",
    space: "Ihren Arbeitsbereich wählen",
    spaceDone: (name: string) => `„${name}“ ist geöffnet. Er behält Ihre Module, Ihre Seiten und Ihren Verlauf.`,
    spaceTodo: "Ein Arbeitsbereich ist ein Ordner, der Ihre Module und Ihre Seiten behält.",
    spaceAction: "Arbeitsbereiche ansehen",
    agent: "Einen Agenten verbinden",
    agentTodo: "Installieren Sie Claude Code, Codex oder OpenCode: Der Agent antwortet auf der Seite Agent.",
    agentDone: (names: string, count: number) =>
      `${names} ${plural(count, "antwortet", "antworten")} auf der Seite Agent.`,
    agentAction: "Agent ansehen",
    ai: "Wählen, wo die KI läuft",
    aiTodo: "Auf diesem Computer, privat und kostenlos, oder über einen Onlinedienst, leistungsfähiger.",
    aiDoneLocal: "Die KI läuft auf diesem Computer.",
    aiDoneOnline: (host: string) => `Die KI läuft über ${host}.`,
    aiAction: "Modelle ansehen",
    module: "Ein erstes Modul installieren",
    moduleTodo:
      "Ein Modul fügt Seiten und Funktionen hinzu: eine Aufgabenverfolgung, Ihre Notizen, Ihre Besprechungen.",
    moduleDone: (count: number) =>
      `${count} ${plural(count, "Modul installiert", "Module installiert")} in diesem Arbeitsbereich.`,
    moduleAction: "Module durchsuchen",
    accounts: "Ihre Konten testen",
    accountsTodo: (count: number) =>
      `${count} ${plural(count, "Konto ist noch nicht bereit", "Konten sind noch nicht bereit")}. Alfred testet ein Konto vor der Nutzung.`,
    accountsDone: "Alle Ihre Konten sind getestet und bereit.",
    accountsAction: "Konten ansehen",
    backups: "Ihre Sicherungen in Sicherheit bringen",
    backupsTodo:
      "Alfred kopiert Ihre Daten jeden Tag auf diesen Computer. Fügen Sie eine Kopie auf einem externen Laufwerk oder in einem synchronisierten Ordner hinzu.",
    backupsDone: (folder: string) => `Eine Kopie Ihrer Daten geht auch nach „${folder}“.`,
    backupsAction: "Ordner wählen…",
    unreadable: (detail: string) => `Dieser Zustand konnte nicht gelesen werden: ${detail}`,
  },
  spaces: {
    yours: "Ihre Arbeitsbereiche",
    leave: "Diesen Arbeitsbereich verlassen",
    welcome: "Begrüßung erneut ansehen",
    welcomeDescription: "Die Vorstellung beim ersten Start, um sie jemandem zu zeigen.",
    closeNamed: (name: string) => `„${name}“ schließen`,
  },
  backups: {
    setting: "Einstellung",
    list: (name: string) => `Sicherungen von „${name}“`,
    toDo: "Zu tun",
    none: "Noch keine Sicherung",
    copyIn: (folder: string) => `Eine Kopie geht auch nach „${folder}“.`,
    copyNone:
      "Kein Ordner gewählt. Ein externes Laufwerk oder ein synchronisierter Ordner schützt Sie vor einem Ausfall.",
  },
  transfer: {
    title: "Daten eines Moduls",
    export: "Daten eines Moduls exportieren",
    exportDescription: "Eine Datei mit seinen Tabellen und Dateien, für einen anderen Computer oder Arbeitsbereich.",
    import: "Daten importieren",
    importDescription: "Ersetzt die Daten eines Moduls durch die einer exportierten Datei.",
    none: "Kein Modul in diesem Arbeitsbereich.",
  },
  ai: {
    place: "Platz auf dem Computer",
  },
  background: {
    keepOnClose: "Alfred im Hintergrund behalten, wenn ich das Fenster schließe",
    keepOnCloseDescription:
      "Das Fenster wird ausgeblendet und Alfred arbeitet weiter. Sein Symbol neben der Uhr öffnet es wieder; „Alfred beenden“ beendet es.",
    launchAtLogin: "Alfred bei der Anmeldung öffnen",
    launchAtLoginDescription: "Alfred startet ausgeblendet: Nur sein Symbol erscheint, neben der Uhr.",
    notRead: "Hintergrund-Einstellungen nicht gelesen",
    loginNotRead: "Start bei der Anmeldung nicht gelesen",
  },
  diagnostic: {
    monitor: "Leistungsmonitor",
    monitorDescription: "Misst, was die Anzeige verlangsamt. Er öffnet sich auch mit Strg+K.",
    open: "Öffnen",
  },
  modules: {
    waiting: "Zu prüfen",
    installed: "Installiert",
    discover: "In Ihren Marktplätzen zu entdecken",
    discoverEmpty: "Ihre Marktplätze bieten kein weiteres Modul an.",
    installedEmpty: "Kein Modul aus einem Marktplatz installiert.",
    describe: (version: string, marketplace: string) =>
      [version ? `Version ${version}` : "", marketplace ? `Marktplatz ${marketplace}` : ""].filter(Boolean).join(" · "),
    stepsLeft: (left: number) => `${left} ${plural(left, "Schritt offen", "Schritte offen")}`,
    resume: "Einrichtung fortsetzen",
    settings: "Einstellungen des Moduls",
    details: (name: string) => `Steckbrief von ${name} ansehen`,
  },
};

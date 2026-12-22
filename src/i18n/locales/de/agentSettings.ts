import type { agentSettings as reference } from "../fr/agentSettings";

/** Libellés de la rubrique `agentSettings` en allemand. Mêmes clés et arguments que `../fr/agentSettings.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const agentSettings: typeof reference = {
  autonomyLevels: {
    ask: {
      label: "Außerhalb seiner Ordner fragen",
      description:
        "Der Agent liest und schreibt ohne Nachfrage im Ordner des Arbeitsbereichs und im Arbeitsordner. Für einen Befehl, Schreiben an anderer Stelle oder Netzwerkzugriff zeigt er Ihnen eine Zustimmungskarte. Die Funktionen Ihrer Module, auch das Senden, laufen ohne Karte.",
    },
    auto: {
      label: "Nie fragen",
      description: "Der Agent fragt nie: Befehle, Schreibzugriffe und Netzwerk, überall, wo er es darf.",
    },
    strict: {
      label: "Immer fragen",
      description:
        "Der Agent fragt vor jedem Schreibzugriff und jedem Befehl um Ihre Zustimmung, auch im Arbeitsbereich.",
    },
  },
  sessions: {
    title: "Sitzungen der Agenten",
    description:
      "Jeder Agent führt mit Ihnen einen einzigen Verlauf. Dahinter beginnt er eine neue Sitzung, wenn der letzte Austausch alt ist, mit seinen Zusammenfassungen und seinem Gedächtnis.",
    after: "Neue Sitzung nach",
    afterDescription: "Zeit ohne Austausch, nach der der Agent die alte Sitzung nicht fortsetzt.",
    hours: (count: number) => `${count} Std.`,
    byDefault: (label: string) => `${label} (Standard)`,
  },
  editor: {
    missingCommand: "Geben Sie den Befehl ein, der den Editor startet.",
    missingPlaceholder: (placeholder: string) =>
      `Fügen Sie ${placeholder} hinzu, um den Ordner an den Editor zu übergeben.`,
    unclosedQuote: "Schließen Sie die Anführungszeichen im Editor-Befehl.",
    title: "Texteditor",
    description: "Öffnet den Arbeitsordner einer Unterhaltung über die Leiste der Agentenseite.",
    enable: "Texteditor aktivieren",
    command: "Startbefehl",
    commandDescription: (placeholder: string) =>
      `Fügen Sie ${placeholder} dort ein, wo der Ordner übergeben werden soll. Anführungszeichen sind nötig, wenn der Pfad Leerzeichen enthält.`,
  },
  harness: {
    checking: "Wird geprüft…",
    unknown: "Status unbekannt",
    checkFailed: (label: string, error: string) => `Der Status von ${label} konnte nicht geprüft werden: ${error}`,
    notInstalled: "Nicht installiert",
    notInstalledDescription: (label: string) =>
      `Auf diesem Computer nicht gefunden. Installieren Sie ${label} und melden Sie sich in einem Terminal an; Alfred erkennt es bei der nächsten Prüfung.`,
    notLoggedIn: "Nicht angemeldet",
    notLoggedInDescription: (label: string) =>
      `Melden Sie sich in einem Terminal bei ${label} an, damit Alfred es nutzen kann.`,
    loggedIn: "Angemeldet",
    installed: "Installiert",
  },
  model: {
    notSecret: "Kein geheimes Modell: Kennzeichnen Sie es unter Einstellungen → KI-Modelle.",
    notInstalled: (label: string) => `${label} (nicht installiert)`,
    default: "Standardmodell",
    list: "Modellliste",
    label: "Modell",
    chooseShown: "Angezeigte Modelle wählen…",
    listUnavailable: (error: string) =>
      `Modellliste nicht verfügbar: ${error} Prüfen Sie, ob das Harness installiert und angemeldet ist.`,
  },
  effort: { label: "Denkaufwand", default: "Standard-Denkaufwand" },
  shownModels: {
    title: (provider: string) => `Modelle von ${provider}`,
    description: (shown: number, total: number) =>
      `${shown} von ${total} angezeigt. Ein ausgeblendetes Modell bleibt nutzbar, wenn es bereits gewählt ist.`,
    search: (provider: string) => `Modelle von ${provider}`,
    defaultReasoning: "Standard-Reasoning",
    emptyTitle: "Kein Modell gefunden",
    emptyDescription: "Ändern Sie Ihre Suche.",
    showAll: "Alle anzeigen",
    hideAll: "Alle ausblenden",
  },
  shownCount: (shown: number, total: number) =>
    `${shown} von ${total} ${plural(total, "Modell", "Modellen")} angezeigt`,
  chooseShownOf: (provider: string) => `Angezeigte Modelle von ${provider} wählen`,
  harnesses: "Harness",
  harnessesDescription:
    "Die Programme, in denen Ihre Agenten laufen: Claude Code, Codex, OpenCode. Installation und Anmeldung erfolgen in einem Terminal.",
  checkAgain: "Harness erneut prüfen",
  noAgentTitle: "Kein Harness installiert",
  noAgentDescription:
    "Installieren Sie Claude Code, Codex oder OpenCode auf diesem Computer und melden Sie sich in einem Terminal an. Prüfen Sie dann erneut: Das Harness erscheint hier und im Menü.",
  notSaved: "Die Agenteneinstellung wurde nicht gespeichert",
  defaults: "Standard",
  defaultsDescription: "Modell und Denkaufwand zu Beginn. Jede Unterhaltung kann sie ändern.",
  conversations: "Unterhaltungen",
  conversationsDescription: "Das Harness und das Modell, die antworten, wenn Sie eine Unterhaltung öffnen.",
  titling: "Titel der Unterhaltungen",
  titlingDescription: "Das Modell, das jeder Unterhaltung einen Titel gibt.",
  pageModel: "Seiten und Funktionen",
  pageModelDescription: "Zum Zusammenfassen, Einordnen oder Verfassen aus Ihren Seiten und Funktionen.",
  sameAsConversations: "Wie die Unterhaltungen",
  autonomy: "Autonomie",
  autonomyDefault: "Standardautonomie",
  autonomyDescription: "Was der Agent tun darf, ohne Sie zu fragen. Jede Unterhaltung kann sie ändern.",
  archived: {
    title: "Archivierte Unterhaltungen",
    titleWithCount: (count: number) => `Archivierte Unterhaltungen · ${count}`,
    actionFailed: "Die Aktion ist fehlgeschlagen.",
    restored: "Unterhaltung wiederhergestellt",
    restoredDescription: (title: string) => `${title} ist wieder auf der Agentenseite.`,
    deleteTitle: (title: string) => `„${title}“ endgültig löschen?`,
    deleteMessage:
      "Ihr Verlauf und ihre Austauschdateien werden gelöscht und können nicht wiederhergestellt werden. Was der Agent im Arbeitsbereich erstellt hat, bleibt erhalten.",
    deleteConfirm: "Endgültig löschen",
    deleted: "Unterhaltung gelöscht",
    deletedAll: "Unterhaltungen gelöscht",
    deletedCount: (count: number) => `${count} ${plural(count, "Unterhaltung", "Unterhaltungen")} gelöscht.`,
    description:
      "Auf der Agentenseite ausgeblendet, ohne etwas zu löschen. Wiederherstellen bringt sie zurück in die Liste.",
    deleteAll: "Alle löschen",
    deleteAllTitle: (count: number) => `Die ${count} archivierten Unterhaltungen löschen?`,
    deleteAllMessage:
      "Ihre Verläufe und Austauschdateien werden gelöscht und können nicht wiederhergestellt werden. Was die Agenten im Arbeitsbereich erstellt haben, bleibt erhalten.",
    empty: "Keine archivierten Unterhaltungen. Archivieren Sie eine Unterhaltung über die Agentenseite.",
    subtitle: (provider: string, date: string) => `${provider} · archiviert am ${date}`,
    unarchive: (title: string) => `${title} wiederherstellen`,
    deleteOne: (title: string) => `${title} endgültig löschen`,
  },
};

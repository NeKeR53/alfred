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
  /** Une fenêtre sans aucun modèle coché. */
  keepOneModel: "Behalten Sie mindestens ein Modell",
  readsSecrets: "Darf geheime Daten lesen",
  readsSecretsWith: (names: string) => `Darf geheime Daten lesen: ${names}`,
  answers: "Um Ihnen zu antworten",
  titles: "Um einen Titel zu geben",
  forModules: "Für Ihre Module",
  /** Ce qu’un agent fait sans demander. */
  rights: {
    title: "Ein neuer Agent ist",
    description: "Alfred auch, und jeder Agent, der Alfred folgt.",
    strict: "Er fragt immer",
    ask: "Frei in seinen Ordnern",
    auto: "Überall frei",
  },
  pause: "Er beginnt neu, mit seinem Gedächtnis, nach einer Pause von",
  hours: (count: number) => `${count} Std.`,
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
  model: {
    notSecret: "Kein geheimes Modell: Kennzeichnen Sie es unter Einstellungen › Modelle.",
    notInstalled: (label: string) => `${label} (nicht installiert)`,
    default: "Standardmodell",
    list: "Modellliste",
    label: "Modell",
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
  checkAgain: "Harness erneut prüfen",
  notSaved: "Die Agenteneinstellung wurde nicht gespeichert",
  sameAsConversations: "Wie die Unterhaltungen",
  archived: {
    resume: "Fortsetzen",
    title: "Archivierte Unterhaltungen",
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
    deleteAll: "Alle löschen",
    deleteAllTitle: (count: number) => `Die ${count} archivierten Unterhaltungen löschen?`,
    deleteAllMessage:
      "Ihre Verläufe und Austauschdateien werden gelöscht und können nicht wiederhergestellt werden. Was die Agenten im Arbeitsbereich erstellt haben, bleibt erhalten.",
  },
};

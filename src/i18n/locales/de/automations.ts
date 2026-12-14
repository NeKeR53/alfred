import type { automations as reference } from "../fr/automations";

/** Libellés de la rubrique `automations` en allemand. Mêmes clés et arguments que `../fr/automations.ts`. */
export const automations: typeof reference = {
  triggerCron: (cron: string) => `Zeitplan ${cron}`,
  triggerWebhook: "Lokaler HTTP-Aufruf",
  triggerScript: "Skript",
  triggerState: (state: string, params: string) => `Wenn sich ${state} ändert${params ? ` (${params})` : ""}`,
  actionFunction: (name: string) => `Funktion ${name}`,
  actionSteps: (count: number, functions: string) => `${count} Schritte: ${functions}`,
  actionScript: (name: string) => `Skript ${name}`,
  actionPageAgent: (page: string, existing: boolean, minutes: number) =>
    `Agent der Seite ${page}${existing ? " in einer bestehenden Unterhaltung" : ""}, höchstens ${minutes} Min.`,
  validationInPage: (page: string, what: string) => `mit dem Agenten der Seite ${page}, ${what}`,
  notSecretModel: (model: string) => `${model} ist kein geheimes Modell.`,
  pageDocument: "Dokument der Seite",
  pageDocumentText: (title: string, id: string) =>
    `Diese Unterhaltung betrifft das Dokument „${title}“ der Seite (Kennung: ${id}).`,
  agentOf: "Welcher Agent",
  spaceAgentOption: "Der Agent von Alfred",
  spaceAgentDescription: "Er ruft die Funktionen des Bereichs auf und schreibt in den Ordner der Automatisierung.",
  pageAgentOption: "Der Agent einer Seite",
  pageAgentDescription:
    "Der Agent der gewählten Seite, wie sie eingestellt: ihr Modell, ihre Funktionen, ihr Ordner und die Skills ihres Moduls.",
  page: "Seite",
  pageSelectDescription:
    "Seiten mit einem Agenten. Eine Seite, die ihre Unterhaltungen selbst platziert, erscheint nach dem ersten Öffnen.",
  noAgentPage: "Keine Seite mit Agent im Bereich.",
  document: "Dokument",
  noDocument: "Kein Dokument",
  documentDescription:
    "Die Dokumente der Seite, die schon eine Unterhaltung haben. Jeder Durchlauf betrifft es und wird mit ihm in der Seite abgelegt.",
  newPageConversationDescription: "Jeder Durchlauf öffnet eine Unterhaltung der Seite, die in ihrer Liste erscheint.",
  targetPageDescription:
    "Eine Unterhaltung dieser Seite im Modus „Nur in seinem Ordner“. Ein Wechsel der Unterhaltung erfordert eine neue Freigabe der Automatisierung.",
  actionAgent: (existing: boolean, minutes: number) =>
    `Agent${existing ? " in einer bestehenden Unterhaltung" : ""}, höchstens ${minutes} min`,

  functionMissingRuns: "Funktion nicht gefunden: Die Ausführungen werden fehlschlagen.",
  onEachCall: "Bei jedem Aufruf seiner Adresse",
  functionMissingCalls: "Funktion nicht gefunden: Die Aufrufe werden fehlschlagen.",
  lastCallFailed: "Der letzte Aufruf ist fehlgeschlagen: siehe Verlauf.",
  badge: {
    invalid: "Zu korrigieren",
    toValidate: "Freizugeben",
    running: "Läuft",
    failed: "Fehlgeschlagen",
    paused: "Pausiert",
    active: "Aktiv",
  },
  validationMessageInConversation: (title: string) => `eine Nachricht in der Unterhaltung „${title}“`,
  validationNewConversation: "eine neue Unterhaltung mit dem Agenten",
  validationAgent: (what: string, minutes: number, instruction: string) =>
    `${what} (höchstens ${minutes} min), Anweisung: „${instruction}“`,
  validationScript: (name: string) => `das Skript ${name} in seinem aktuellen Zustand`,
  validationIf: (condition: string) => ` wenn ${condition}`,
  validationMessage: (trigger: string, what: string) => `${trigger}: Sie startet ${what}, ohne Sie zu fragen.`,

  title: "Automatisierungen",
  notRead: (error: string) => `Die Automatisierungen konnten nicht gelesen werden. ${error}`,
  sectionDescription: "Was das Modul von selbst startet, solange Alfred geöffnet ist.",
  followInActivity: "In Aktivität verfolgen",
  running: "läuft",
  failedAt: (when: string) => `fehlgeschlagen um ${when}`,
  succeededAt: (when: string) => `erfolgreich um ${when}`,
  neverRun: "nie gestartet",

  triggerData: "Daten des Auslösers",
  marker: (name: string) => `Aus der Automatisierung „${name}“`,
  runImpossible: (title: string, why: string) => `Ausführung nicht möglich: Die Unterhaltung „${title}“ ${why}.`,
  conversationDeleted: "wurde gelöscht",
  conversationArchived: "ist archiviert",
  conversationTitle: (name: string) => `${name} · Automatisierung`,
  conversationOrigin: (name: string) => `die Automatisierung „${name}“`,

  inputNotObject: 'Die Eingabe muss ein JSON-Objekt sein, zum Beispiel {} oder { "projekt": "ACME" }.',
  inputReserved: "Der Schlüssel „event“ ist reserviert: Er erhält, was der Auslöser liefert.",
  inputUnreadable: "Unlesbares JSON: Prüfen Sie die Anführungszeichen und Kommas.",
  scriptCreated: "Skript erstellt",
  modified: "Automatisierung geändert",
  created: "Automatisierung erstellt",
  editTitle: (name: string) => `„${name}“ bearbeiten`,
  newTitle: "Neue Automatisierung",
  formDescription: "Eine Aktion, die ohne Sie startet, solange Alfred geöffnet ist.",
  cancel: "Abbrechen",
  save: "Speichern",
  name: "Name",
  namePlaceholder: "Mahnungen für offene Rechnungen",
  action: "Aktion",
  stepsOption: "Funktionen, der Reihe nach",
  stepsDescription:
    "Eine oder mehrere Funktionen; die Ausgabe eines Schritts kann den nächsten speisen, mit einfachen Bedingungen.",
  scriptOption: "Skript",
  scriptDescription:
    "Eine Funktion, die die anderen mit eigener Logik verkettet (Python oder TypeScript). Ihr Code gehört zu Ihrer Freigabe.",
  agentOption: "Agent",
  agentDescription: "Eine unbeaufsichtigte Unterhaltung mit dem Agenten von Alfred oder dem einer Seite.",
  step: (index: number) => `Schritt ${index}`,
  function: "Funktion",
  noFunction: "Keine Funktion im Arbeitsbereich: Bitten Sie den Agenten um eine.",
  account: "Konto",
  accountDescription: "Wird der Funktion in input.instance übergeben.",
  noAccount: "Keines (Standardkonto)",
  input: "Eingabe (JSON)",
  inputFirstDescription:
    'Objekt, das der Funktion übergeben wird. Ein Wert "$event.body.id" wird durch die Daten des Auslösers ersetzt.',
  inputNextDescription:
    'Ein Wert "$prev.total" (vorheriger Schritt), "$steps.1.items" oder "$event.body.id" wird durch den gelesenen Wert ersetzt.',
  when: "Nur ausführen, wenn",
  whenFirstPlaceholder: "$event.body.type == zahlung",
  whenNextPlaceholder: "$prev.total > 0",
  whenDescription:
    "Ein Vergleich: == != > >= < <= contient (enthält) existe (existiert) vide (leer) non-vide (nicht leer). Leer: immer.",
  stopIf: "Danach anhalten, wenn",
  stopIfPlaceholder: "$prev.rest == 0",
  continueOnError: "Fortfahren, wenn sie fehlschlägt",
  removeStep: (index: number) => `Schritt ${index} entfernen`,
  addStep: "Schritt hinzufügen",
  script: "Skript",
  scriptSelectDescription:
    "Eine Funktion des Arbeitsbereichs. Sie erhält input.event und ruft die anderen über functions.call auf.",
  newPythonScript: "Neues Python-Skript",
  newTypeScriptScript: "Neues TypeScript-Skript",
  scriptNotOpened: "Das Skript hat sich nicht geöffnet",
  openScript: "Skript öffnen",
  instruction: "Anweisung",
  instructionPlaceholder:
    "Lies die seit mehr als 30 Tagen offenen Rechnungen und mahne jeden Kunden über seine Versandfunktion.",
  instructionDescription:
    "Der Agent erhält auch die Daten des Auslösers. Niemand schaut zu: Er ruft die Funktionen des Arbeitsbereichs auf und schreibt in seinen Ordner, sonst nichts, und stellt keine Fragen.",
  maxDuration: "Höchstdauer",
  minutesUnit: "Minuten",
  maxDurationExisting:
    "Einschließlich der Wartezeit auf seinen Zug. Danach verlässt die Nachricht die Warteschlange oder der Zug wird angehalten, und die Ausführung zählt als Fehlschlag.",
  maxDurationNew: "Danach wird die Unterhaltung angehalten und die Ausführung zählt als Fehlschlag.",
  conversation: "Unterhaltung",
  newConversationOption: "Eine neue Unterhaltung bei jeder Ausführung",
  newConversationDescription: "Jede Ausführung öffnet ihre eigene Unterhaltung, im Ordner der Automatisierung.",
  existingConversationOption: "Eine bestehende Unterhaltung",
  existingConversationDescription:
    "Jede Ausführung fügt ihr die Anweisung hinzu, markiert mit „Aus der Automatisierung“. Arbeitet der Agent dort, wartet die Nachricht, bis sie an der Reihe ist.",
  targetConversation: "Ziel-Unterhaltung",
  choose: "Auswählen…",
  loading: "Wird geladen…",
  notOnlyFolder: (title: string) => `${title} (Modus: nicht nur sein Ordner)`,
  targetDescription:
    "Nur eine Unterhaltung im Modus „Nur in seinem Ordner“. Ein Wechsel der Unterhaltung erfordert eine neue Freigabe der Automatisierung.",
  trigger: "Auslöser",
  cronOption: "Zeitplan",
  cronDescription: "Zu festen Zeiten, in Ortszeit.",
  webhookOption: "Lokaler HTTP-Aufruf",
  webhookDescription:
    "Ein Dienst (Webhook) oder ein anderes Programm ruft seine lokale Adresse mit seinem Geheimnis auf.",
  scriptTriggerOption: "Skript",
  scriptTriggerDescription:
    "Eine Seite, eine Funktion oder ein Skript des Arbeitsbereichs startet sie über automations.trigger.",
  stateOption: "Ein Zustand ändert sich",
  stateDescription:
    "Wenn sich Daten eines Dienstes ändern (ein neues Ticket, eine CI, die rot wird). Aktiv hält sie diese Daten aktuell, auch ohne geöffnete Seite.",
  state: "Zustand",
  noState: "Kein Modul deklariert einen Zustand: Ein Dienstmodul deklariert welche (bitten Sie den Agenten darum).",
  parameter: (name: string) => `Parameter ${name}`,
  parameterDescription: "Leer: der Zustand ohne diesen Parameter.",
  cron: "Zeitplan (cron)",
  cronHelp:
    "Minute, Stunde, Tag, Monat, Wochentag. 0 8 * * 1-5: um 8:00 Uhr von Montag bis Freitag. */15 * * * *: jede Viertelstunde.",
  enabledOnSave: "Aktiv, sobald gespeichert",
  enabledDescription: "Sonst wartet sie pausiert: Sie aktivieren sie in ihrer Zeile.",
};

import type { automations as reference } from "../fr/automations";

/** Libellés de la rubrique `automations` en allemand. Mêmes clés et arguments que `../fr/automations.ts`. */
export const automations: typeof reference = {
  triggerCron: (cron: string) => `Zeitplan ${cron}`,
  triggerDaily: (time: string) => `Täglich um ${time}`,
  triggerDays: (days: string, time: string) => `${days} um ${time}`,
  triggerWebhook: "Lokaler HTTP-Aufruf",
  triggerScript: "Skript",
  triggerContinuous: "Fortlaufend",
  /** « 14:02 », ou le jour et l’heure. */
  listeningSince: (at: string) => `Lauscht seit ${at}`,
  triggerState: (state: string, params: string) => `Wenn sich ${state} ändert${params ? ` (${params})` : ""}`,
  timed: {
    once: (at: string) => `Einmal, ${at}`,
    onChange: "Wenn sich ein Termin ändert",
    rule: (minutes: number, offset: string, end: boolean, meeting: boolean, one: boolean) => {
      const each = meeting ? (one ? "der Besprechung" : "jeder Besprechung") : one ? "dem Termin" : "jedem Termin";
      const of = meeting ? (one ? "der Besprechung" : "jeder Besprechung") : one ? "des Termins" : "jedes Termins";
      if (minutes === 0) return `Zu ${end ? "Ende" : "Beginn"} ${of}`;
      const side = minutes < 0 ? "vor" : "nach";
      if (end) return `${offset} ${side} Ende ${of}`;
      return minutes < 0 ? `${offset} vor ${each}` : `${offset} nach Beginn ${of}`;
    },
    next: (at: string, side: "before" | "after" | "at", title: string) =>
      `Nächste: ${at}, ${side === "before" ? "vor " : side === "after" ? "nach " : ""}„${title}“`,
    finished: {
      ok: (at: string) => `Erledigt am ${at}`,
      error: (at: string) => `Fehlgeschlagen am ${at}`,
      stopped: (at: string) => `Angehalten am ${at}`,
      dropped: (at: string) => `Verworfen am ${at}`,
      cancelled: (at: string) => `Termin abgesagt, ${at}`,
      running: (at: string) => `Gestartet am ${at}`,
    },
    done: "Erledigt",
    group: "Erledigt",
    upcoming: "Erinnerungen und Kalender",
    onceOption: "Nur einmal",
    onceDescription: "Zu einem bestimmten Datum und einer Uhrzeit.",
    calendarOption: "Nach dem Kalender",
    calendarDescription: "Vor oder nach einem Termin, oder wenn er sich ändert.",
    onceAt: "Datum und Uhrzeit",
    source: "Kalenderquelle",
    sourceDescription:
      "Das Skript eines Agenten, das die Termine liest. Fragen Sie den Agenten für den Kalender danach.",
    noSource: "Kein Agentenskript. Bitten Sie den Agenten für den Kalender, eines zu schreiben.",
    on: "Sie startet",
    onTime: "Vor oder nach einem Termin",
    minutes: "Minuten",
    side: "Vor oder nach",
    before: "Vor",
    after: "Nach",
    anchor: "Bezogen auf",
    start: "Den Beginn",
    end: "Das Ende",
    title: "Titel enthält",
    withGuests: "Nur mit Gästen",
    allDay: "Auch ganztägige Termine",
  },
  actionFunction: (name: string) => `Funktion ${name}`,
  actionSteps: (count: number, functions: string) => `${count} Schritte: ${functions}`,
  actionScript: (name: string) => `Skript ${name}`,
  actionPageAgent: (page: string, existing: boolean, minutes: number) =>
    `Agent der Seite ${page}${existing ? " in einer bestehenden Unterhaltung" : ""}, höchstens ${minutes} Min.`,
  notSecretModel: (model: string) => `${model} ist kein geheimes Modell.`,
  pageDocument: "Dokument der Seite",
  pageDocumentText: (title: string, id: string) =>
    `Diese Unterhaltung betrifft das Dokument „${title}“ der Seite (Kennung: ${id}).`,
  actionAgent: (existing: boolean, minutes: number) =>
    `Agent${existing ? " in einer bestehenden Unterhaltung" : ""}, höchstens ${minutes} min`,

  functionMissingRuns: "Funktion nicht gefunden: Die Ausführungen werden fehlschlagen.",
  onEachCall: "Bei jedem Aufruf seiner Adresse",
  functionMissingCalls: "Funktion nicht gefunden: Die Aufrufe werden fehlschlagen.",
  lastCallFailed: "Der letzte Aufruf ist fehlgeschlagen: siehe Verlauf.",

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
  stepsOption: "Schritte, der Reihe nach",
  stepsDescription:
    "Funktionen und Fähigkeiten von Alfred. Ein Agent startet nur, wenn ein Skript ihn mit „launch“ anfordert.",
  scriptOption: "Skript",
  scriptDescription: "Eine Funktion, die die anderen mit eigener Logik verkettet (Python oder TypeScript).",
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
  convertDraft: (name: string, id: string) =>
    `Die Automatisierung „${name}“ (id: ${id}) startet direkt einen Agenten. Wandle sie in ein Skript um, ohne ihre id zu ändern.`,
  askAlfred: "Alfred fragen",
  alfredNotOpened: "Alfred wurde nicht geöffnet",
  minutesUnit: "Minuten",
  maxDurationExisting:
    "Einschließlich der Wartezeit auf seinen Zug. Danach verlässt die Nachricht die Warteschlange oder der Zug wird angehalten, und die Ausführung zählt als Fehlschlag.",
  maxDurationNew: "Danach wird die Unterhaltung angehalten und die Ausführung zählt als Fehlschlag.",
  newConversationOption: "Eine neue Unterhaltung bei jeder Ausführung",
  existingConversationOption: "Eine bestehende Unterhaltung",
  choose: "Auswählen…",
  loading: "Wird geladen…",
  targetDescription:
    "Eine bestehende Unterhaltung: Der Durchlauf nutzt ihren Modus. „Immer fragen“ passt nicht, weil niemand antwortet.",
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
  continuousOption: "Fortlaufend",
  continuousDescription:
    "Solange Alfred geöffnet ist, startet sie erneut, sobald sie endet. Zum Lauschen auf einen Dienst, der die Verbindung offen hält.",
  state: "Zustand",
  noState: "Kein Modul deklariert einen Zustand: Ein Dienstmodul deklariert welche (bitten Sie den Agenten darum).",
  parameter: (name: string) => `Parameter ${name}`,
  parameterDescription: "Leer: der Zustand ohne diesen Parameter.",
  cron: "Zeitplan (cron)",
  cronHelp:
    "Minute, Stunde, Tag, Monat, Wochentag. 0 8 * * 1-5: um 8:00 Uhr von Montag bis Freitag. */15 * * * *: jede Viertelstunde.",
  enabledOnSave: "Aktiv, sobald gespeichert",
  enabledDescription: "Sonst wartet sie pausiert: Sie aktivieren sie in ihrer Zeile.",
  // Étapes capacité et agent (A-21, A-22).
  stepCapabilityLabel: (capability: string) => `Fähigkeit ${capability}`,
  stepAgentLabel: (agent: string) => `Agent ${agent}`,
  stepPageAgentLabel: (page: string) => `Agent der Seite ${page}`,
  stepData: "Daten der Automatisierung",
  stepKind: "Was der Schritt startet",
  stepKindFunction: "Eine Funktion",
  stepKindCapability: "Eine Fähigkeit von Alfred",
  capability: "Fähigkeit",
  capabilityDescription: "Ein Dienst von Alfred, ohne ein Skript zu schreiben.",
  capabilities: {
    "ai.decide": {
      label: "Ja oder nein entscheiden (ai.decide)",
      description:
        "Ja oder nein zu einem Text, lokal. Gibt answer (wahr oder falsch) und probability zurück: Der nächste Schritt prüft „$prev.answer == true“.",
      example: `{\n  "text": "$prev.sujet",\n  "question": "Ist diese E-Mail wichtig?"\n}`,
    },
    "ai.oneShot": {
      label: "Das Modell fragen (ai.oneShot)",
      description:
        "Eine Antwort des Seitenmodells nach dem angegebenen JSON-Schema: zusammenfassen, extrahieren, einordnen.",
      example: `{\n  "instruction": "Fasse diese E-Mail in einem Satz zusammen.",\n  "context": "$prev",\n  "schema": { "type": "object", "properties": { "resume": { "type": "string" } } }\n}`,
    },
    "shell.notify": {
      label: "Benachrichtigen (shell.notify)",
      description: "Eine Benachrichtigung von Alfred, und vom System, wenn Alfred verborgen ist.",
      example: `{\n  "title": "Wichtige E-Mail",\n  "description": "$prev.sujet",\n  "tone": "info"\n}`,
    },
  },
  stepAgentDescription:
    "Alfred, einer Ihrer Agenten oder der Agent einer Seite. Niemand schaut zu: dieselben Grenzen wie bei einer Agent-Aktion.",
  stepAskLabel: "Frage an den Benutzer",
  stepKindAsk: "Eine Frage an den Benutzer",
  askQuestion: "Frage",
  askQuestionPlaceholder: "Soll ich das Jira-Ticket für diese E-Mail anlegen?",
  askQuestionDescription:
    "Sie erscheint in der Pille, mit höchstens 120 Zeichen. „$prev.betreff“ allein wird durch den gelesenen Wert ersetzt.",
  askChoices: "Optionen, eine pro Zeile",
  askChoicesDescription:
    "1 bis 4 Optionen mit höchstens 20 Zeichen (2 mit anzuzeigendem Inhalt). Der Schritt liefert { answer, choice }: Der nächste Schritt prüft „$prev.choice == 1“.",
  askShowLabel: "Titel des anzuzeigenden Inhalts",
  askShowBody: "Anzuzeigender Inhalt",
  askShowDescription:
    "Optional. „Zeig es mir“ öffnet ihn groß: ein Entwurf, eine Zusammenfassung. „$prev.entwurf“ allein wird durch den gelesenen Wert ersetzt.",
  askMinutes: "Maximale Wartezeit",
  askMinutesDescription: "Ohne Antwort in dieser Zeit stoppt der Lauf, und der Verlauf vermerkt es.",
  supervisionLegend: "Verantwortlicher Agent",
  owner: "Verantwortlich",
  ownerDescription:
    "Startet diese Automatisierung neu und korrigiert sie. Standard: der Agent der Kalenderquelle oder der Autor ihres Skripts, sonst Alfred.",
  agentsLoading: "Agenten werden geladen…",
  exceptions: (agent: string) => `Ausnahmen an ${agent} übergeben`,
  exceptionsDescription:
    "Ein Fehler oder die Bedingung unten startet den Agenten mit dem Bericht. Ein normaler Lauf startet nichts.",
  exceptionIf: "Auch eine Ausnahme, wenn",
  exceptionIfPlaceholder: "$steps.1.confidence < 0.7",
  exceptionIfDescription: "Ein Vergleich, der nach dem Lauf gelesen wird: zum Beispiel eine unsichere Entscheidung.",
  review: "Überprüfung durch den Agenten",
  reviewOptions: { never: "Nie", daily: "Jeden Tag", weekly: "Jede Woche" },
  reviewDescription:
    "Um 8:30 Uhr (montags bei wöchentlich) liest der Agent die Berichte. Er kann eine Korrektur anwenden; die vorherige Version bleibt im Protokoll.",
  notifyWhenActing: "Mich benachrichtigen, wenn sie handelt",
  notifyWhenActingDescription:
    "Eine Benachrichtigung bei jedem Lauf, der bis zum Ende geht. Ein Fehler benachrichtigt immer.",
  supervision: {
    stoppedTitle: (n: number) => (n === 1 ? "1 Automatisierung angehalten" : `${n} Automatisierungen angehalten`),
    stoppedDescription: (names: string, n: number) =>
      n === 1
        ? `Sie hat direkt einen Agenten gestartet: ${names}. Nichts wird gelöscht. Alfred kann sie in ein Skript umwandeln.`
        : `Sie haben direkt einen Agenten gestartet: ${names}. Nichts wird gelöscht. Alfred kann sie in Skripte umwandeln.`,
    handToAlfred: "Alfred übergeben",
    handDraft: (names: string) =>
      `Diese Automatisierungen starten direkt einen Agenten: ${names}. Wandle sie in Skripte um, ohne ihre id zu ändern.`,
    reportTitle: (name: string) => `Lauf von „${name}“`,
    resumeFailed: "Dieser Lauf konnte nicht fortgesetzt werden",
    resumeWith: (agent: string) => `Mit ${agent} fortsetzen`,
    resumeWithAgent: "Mit einem Agenten fortsetzen",
    failedTitle: (name: string) => `„${name}“ ist fehlgeschlagen`,
    actedTitle: (name: string) => `„${name}“ hat gehandelt`,
    recoveredTitle: (name: string) => `„${name}“ läuft wieder`,
    stuckTitle: (name: string, since: string) => `„${name}“ wurde seit ${since} nicht erledigt`,
    open: "Öffnen",
  },
};

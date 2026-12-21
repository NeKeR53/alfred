/** Texte der Blase von Alfred (AP-2 bis AP-5), auf Deutsch. Referenz: `../fr/pill.ts`. */
export const pill = {
  name: "Alfred",
  idle: "Ich höre zu, sobald Sie sprechen",
  listening: "Ich höre zu…",
  typingPlaceholder: "Fragen Sie Alfred…",
  typingLabel: "Nachricht an Alfred",
  changePlaceholder: "Was soll sich ändern?",
  thinking: "Alfred denkt nach…",
  done: "Notiert.",
  open: "Öffnen",
  close: "Schließen",
  send: "Senden",
  write: "Schreiben",
  showMe: "Zeig es mir",
  conversationTitle: "Blase",
  work: {
    step: (position: number, total: number) => `Schritt ${position} von ${total}`,
    works: (agent: string) => `${agent} arbeitet`,
  },
  card: {
    region: "Antwort von Alfred",
    answer: "Hier ist meine Antwort.",
    failed: "Ich konnte es nicht abschließen.",
    report: "Die Arbeit ist fertig.",
    failure: "Fehlgeschlagen",
  },
  approval: {
    context: "Zustimmung nötig",
    allow: "Erlauben",
    allowAlways: "Immer hier",
    deny: "Ablehnen",
    see: "Ansehen",
    hint: "oder sagen Sie „erlaube“",
  },
  preview: {
    ask: (action: string) => `${action}?`,
    hint: (action: string) => `oder sagen Sie „${action.toLowerCase()}“`,
    noAction: "Nichts zu senden: schließen oder eine Änderung verlangen.",
    change: "Ändern",
    cancel: "Abbrechen",
    sources: "Aus dem Gedächtnis übernommen",
  },
  live: {
    listening: "Ich höre zu. Sagen Sie „das ist alles“, um zu enden.",
    end: "Beenden",
    stopVoice: "Stimme stoppen",
  },
  meeting: {
    context: "Frage in der Besprechung",
    answerLabel: "Vorbereitete Antwort",
    searching: "Ich suche…",
    say: "Sagen",
    cancel: "Abbrechen",
    speaking: "Alfred spricht in der Besprechung…",
    done: "In der Besprechung gesagt.",
    failed: "Alfred hat nichts vorzuschlagen.",
  },
  activities: {
    stop: "Stoppen",
    open: "Öffnen",
    stopFailed: "Die Aktivität konnte nicht gestoppt werden.",
  },
  shortcuts: {
    title: "Blase und Stimme",
    description:
      "Überall auf dem Computer, auch wenn Alfred ausgeblendet ist. Klicken Sie auf ein Kürzel und drücken Sie dann die Tasten.",
    notRead: "Die Tastenkürzel der Blase konnten nicht gelesen werden",
    notActive: (label: string) => `Das Tastenkürzel „${label}“ ist nicht aktiv`,
    actions: {
      pill: {
        label: "Blase öffnen",
        description:
          "Gedrückt halten: diktieren, loslassen zum Senden. Kurz drücken: sprechen, bei einer Pause wird gesendet. Zweimal drücken: fortlaufend sprechen. Esc schließt.",
      },
      dictate: {
        label: "Alfred diktieren",
        description:
          "Gedrückt halten: sprechen, loslassen zum Senden. Kurz drücken: Das Mikrofon bleibt offen, ein zweiter Druck sendet. Esc bricht ab.",
      },
      write: { label: "Alfred schreiben", description: "Die Blase öffnet sich, bereit zum Tippen." },
      live: {
        label: "Fortlaufend sprechen",
        description: "Das Sprachgespräch beginnt; ein zweiter Druck oder Esc beendet es.",
      },
      bar: {
        label: "Blase ein- oder ausblenden",
        description:
          "Die Blase bleibt auf dem Bildschirm, außer Sie blenden sie hier aus. Eine Antwort, eine Frage oder ein anderes Tastenkürzel holt sie zurück. Esc blendet sie nicht aus.",
      },
      meeting: {
        label: "In der Besprechung antworten",
        description:
          "Während einer von Alfred aufgezeichneten Besprechung: Er erkennt die gestellte Frage und bereitet eine kurze Antwort vor. „Sagen“ spielt sie in der Besprechung ab, mit seiner Stimme und in seinem Namen. Ein zweiter Druck oder Esc bricht ab.",
      },
    },
  },
  settings: {
    title: "Blase",
    description:
      "Sprechen Sie mit Alfred, ohne sein Fenster zu öffnen: Unten auf dem Bildschirm bleibt eine Blase. Ihre Tasten stellen Sie unter „Tastenkürzel“ ein.",
    showActivities: "Zeigen, was Alfred im Hintergrund tut",
    showActivitiesDescription: "Einem Meeting zuhören, lesen, warten: Die Blase zeigt es, solange es dauert.",
    activitiesNotRead: "Die Einstellung der Aktivitäten konnte nicht gelesen werden",
    live: "Sprachgespräch",
    liveDescription:
      "Drücken Sie das Tastenkürzel zweimal oder „Fortlaufend sprechen“ im Symbolmenü: Sprechen Sie, Alfred antwortet laut und hört dann wieder zu. „Das ist alles“, Esc oder das Tastenkürzel beenden.",
    liveSilence: "Ende eines Satzes",
    liveSilenceDescription: "Die Stille, nach der Ihr Satz an Alfred geht.",
    liveIdle: "Stopp ohne Sprache",
    liveIdleDescription: "Das Gespräch endet, wenn so lange niemand spricht.",
    liveBargeIn: "Alfred durch Sprechen unterbrechen",
    liveBargeInDescription:
      "Nur mit Kopfhörer: ohne ihn würde das Mikrofon Alfred hören. Sonst „Stimme stoppen“ in der Blase.",
    liveNotRead: "Die Einstellungen des Sprachgesprächs konnten nicht gelesen werden",
    liveSilences: {
      "600": "0,6 Sekunden",
      "800": "0,8 Sekunden",
      "900": "0,9 Sekunden",
      "1200": "1,2 Sekunden",
      "1600": "1,6 Sekunden",
    },
    liveIdles: {
      "15": "15 Sekunden",
      "30": "30 Sekunden",
      "60": "1 Minute",
      "120": "2 Minuten",
      "0": "Nie",
    },
  },
  conversationDeleted: "Die Unterhaltung dieser Frage wurde gelöscht: Die Antwort wird nirgendwohin gesendet.",
  conversationUnreadable: "Die Unterhaltung der Blase konnte nicht gelesen werden: Es wurde nichts gesendet.",
  conversationArchived: "Die Unterhaltung dieser Frage ist archiviert: Holen Sie sie aus dem Archiv, um zu antworten.",
};

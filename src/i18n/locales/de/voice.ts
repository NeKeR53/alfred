import type { voice as reference } from "../fr/voice";

/** Libellés de la rubrique `voice` en allemand. Mêmes clés et arguments que `../fr/voice.ts`. */
export const voice: typeof reference = {
  languages: { fr: "Französisch", en: "Englisch", auto: "Automatische Erkennung" },
  sample: "Guten Tag. Ich bin Alfred, zu Ihren Diensten.",
  quoted: (text: string) => `„${text}“`,
  pauses: {
    "0": "Nie",
    "1000": "1 Sekunde",
    "1500": "1,5 Sekunden",
    "2000": "2 Sekunden",
    "3000": "3 Sekunden",
  },
  meetingMic: {
    title: "Besprechungsmikrofon",
    description:
      "Damit Alfred in einer Besprechung antwortet (Teams, Meet, Zoom): Wählen Sie das virtuelle Mikrofon als Mikrofon in der Besprechungs-App. Alfred sendet Ihr Mikrofon ständig hinein, und seine Stimme, wenn er antwortet.",
    device: "Virtuelles Mikrofon",
    none: "Keines",
    unknown: "Suche…",
    enable: "Mein Mikrofon ins Besprechungsmikrofon senden",
    enableDescription: "Ihr Mikrofon geht ohne Unterbrechung ins virtuelle Mikrofon, auch während Alfred spricht.",
    notRead: "Das Besprechungsmikrofon konnte nicht gelesen werden",
    missingTitle: "Installieren Sie ein virtuelles Mikrofon",
    installMac:
      "Installieren Sie BlackHole 2ch (kostenlos, existential.audio/blackhole, oder „brew install blackhole-2ch“). Alfred findet es von selbst in wenigen Sekunden.",
    installWindows:
      "Installieren Sie VB-Cable (kostenlos, vb-audio.com/Cable) und starten Sie den Computer neu. Alfred findet es von selbst in wenigen Sekunden.",
    installOther: "Installieren Sie ein virtuelles Mikrofon: BlackHole unter macOS, VB-Cable unter Windows.",
    found: (device: string) =>
      `„${device}“ ist installiert. Schalten Sie den Schalter ein und wählen Sie es in der Besprechungs-App als Mikrofon.`,
    activeTitle: "Bereit für die Besprechung",
    active: (input: string, device: string) =>
      `„${input}“ geht in „${device}“. Wählen Sie in der Besprechungs-App „${device}“ als Mikrofon.`,
    lostTitle: "Die Besprechung hört Sie nicht mehr",
    lostHelp:
      "Alfred versucht es alle 3 Sekunden erneut. Wählen Sie bis dahin Ihr echtes Mikrofon in der Besprechungs-App.",
    back: "Die Besprechung hört Sie wieder",
  },
  sections: {
    voice: "Stimme",
    dictation: "Diktat",
    reading: "Vorlesen",
    notifications: "Benachrichtigungen",
    agent: "Agent",
  },
  systemVoicesFailed: "Die Systemstimmen konnten nicht gelesen werden",
  notSaved: "Die Stimmeinstellung wurde nicht gespeichert",
  unavailable: "Stimmeinstellungen nicht verfügbar",
  statusNotRead: "Sprachstatus nicht gelesen",
  loading: (title: string) => `Wird geladen: ${title}`,
  cloneVoice: "Zu klonende Stimme",
  cloneVoiceDescription: "Eine WAV-Aufnahme von einigen Sekunden.",
  cloneVoicePlaceholder: "die Stimme des Butlers",
  referenceText: "Text der Aufnahme",
  referenceTextDescription: "Was gesagt wird, Wort für Wort.",
  systemVoice: "Systemstimme",
  systemVoiceDescription: "Standardmäßig eine tiefe Stimme eines älteren Mannes.",
  systemDefault: "Standardstimme des Systems",
  rate: "Sprechtempo",
  rateDescription: "In Wörtern pro Minute; eine ruhige Aussprache liegt bei etwa 160.",
  rateDefault: "Das der Stimme",
  wordsPerMinute: (rate: number) => `${rate} Wörter pro Minute`,
  models: "Modelle der Stimme",
  modelsDescription: "Das Diktiermodell und die Stimme von Alfred werden unter KI-Modelle gewählt.",
  chooseModels: "Modelle wählen…",
  voiceDescription:
    "Diktat auf der Agentenseite, Vorlesen der Antworten und eine Stimme für die Seiten des Arbeitsbereichs.",
  enable: "Stimme aktivieren",
  enableDescription:
    "Aktiviert, lädt die Stimme von Alfred beim Start (≈ 3 GB Arbeitsspeicher), um ohne Wartezeit zu antworten. Deaktiviert, läuft nichts.",
  dictationDescription:
    "Auf diesem Computer, mit einem einmal heruntergeladenen Modell: Ihre Stimme geht nicht ins Netz.",
  allowDictation: "Diktat erlauben",
  allowDictationDescription: "Gesperrt öffnet sich das Mikrofon nirgends mehr. Das Vorlesen läuft weiter.",
  language: "Diktiersprache",
  languageDescription: "Die Sprache, in der Sie diktieren.",
  dictationBlocked: "Das Diktat ist gesperrt: Kein Mikrofon öffnet sich.",
  dictationReady: "Das Diktat ist bereit: Mikrofonknopf auf der Agentenseite.",
  readingDescription:
    "Die Stimme von Alfred ist die eines älteren Butlers mit tiefer Stimme. Sie wird unter KI-Modelle gewählt.",
  trial: "Probe",
  stop: "Anhalten",
  listen: "Probe anhören",
  qwenMissing: "Die Stimme von Alfred ist nicht installiert: In der Zwischenzeit spricht die Systemstimme.",
  notificationsDescription:
    "Benachrichtigungen, die von den Seiten und Funktionen des Arbeitsbereichs gesendet werden.",
  readNotifications: "Benachrichtigungen vorlesen",
  readNotificationsDescription:
    "Titel und Text jeder Benachrichtigung werden vorgelesen, außer während eines Diktats oder eines anderen Vorlesens.",
  agentDescription: "Die Stimme auf der Agentenseite und in der Blase.",
  readReplies: "Antworten auf diktierte Anfragen vorlesen",
  readRepliesDescription:
    "Alfred sagt nur das Nützliche, in ein oder zwei Sätzen: nie einen Entwurf, eine Tabelle oder Code. Der vollständige Text bleibt in der Unterhaltung. Erneutes Öffnen des Mikrofons oder Esc beendet die Stimme.",
  readPillTyped: "Auch in der Blase getippte Antworten vorlesen",
  readPillTypedDescription: "Aus: Alfred spricht nur, wenn Sie mit ihm gesprochen haben.",
  stopVoice: "Stimme anhalten",
  pauseSend: "Nach einer Stille senden",
  pauseSendDescription:
    "Während eines Diktats sendet eine Pause dieser Länge nach dem Sprechen die Nachricht, ohne Klick.",
  path: {
    empty: (placeholder: string) => ` Leer: ${placeholder}.`,
    edit: (label: string) => `Ändern: ${label}`,
    save: "Speichern",
    path: "Pfad",
    pick: (label: string) => `Datei wählen: ${label}`,
    clear: (label: string) => `Leeren: ${label}`,
  },
  button: {
    stopReading: "Vorlesen anhalten",
    turnOff: "Stimme ausschalten",
    turnOn: "Stimme aktivieren",
    opening: "Mikrofon wird geöffnet",
    transcribing: "Transkription läuft",
    finish: "Diktat beenden und senden",
    dictate: "Nachricht diktieren",
    statusNotRead: (reason: string) => `Sprachstatus nicht gelesen: ${reason}`,
  },
  errors: {
    dictation: "Diktat nicht möglich",
    transcription: "Transkription nicht möglich",
    reading: "Vorlesen nicht möglich",
    notChanged: "Die Stimme wurde nicht geändert",
  },
};

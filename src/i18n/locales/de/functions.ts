import type { functions as reference } from "../fr/functions";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés de la rubrique `functions` en allemand. Mêmes clés et arguments que `../fr/functions.ts`. */
export const functions: typeof reference = {
  jsonInvalid: (error: string) => `Geben Sie eine gültige JSON-Eingabe ein (${error}).`,
  tryTitle: (id: string) => `„${id}“ ausprobieren`,
  close: "Schließen",
  run: "Ausführen",
  realCall:
    "Der Aufruf ist echt: Die Funktion läuft mit ihren Clients und ihrer Datenbank, und die Ausführung wird protokolliert.",
  input: "Eingabe (JSON)",
  inputPrefilled: "Vorausgefüllt nach dem Eingabeschema der Funktion.",
  inputUndescribed: "Die Funktion beschreibt ihre Eingabe nicht.",
  running: "Wird ausgeführt…",
  output: "Ausgabe",
  noOutput: "(keine Ausgabe)",
  runFailed: "Ausführung fehlgeschlagen",
  error: "Fehler",
  blockedMissing: "Funktion noch nicht geschrieben.",
  blockedBroken: "Die Funktion kompiliert nicht.",
  badges: {
    running: "Läuft",
    passed: "Bestanden",
    failed: "Fehlgeschlagen",
    skipped: "Übersprungen",
    waiting: "Wartend",
  },
  outputReceived: "Erhaltene Ausgabe",
  launchWritesTitle: (count: number) => `${count} ${plural(count, "Schreibtest", "Schreibtests")} starten?`,
  launchWritesMessage:
    "Diese Tests ändern den Dienst wirklich (Erstellung, Kommentar, Statusänderung…), auf den von Ihnen angegebenen Zielen. Sie laufen nur einmal, jetzt.",
  launch: "Starten",
  verifyTitle: (module: string) => `Die Funktionen von ${module} prüfen`,
  verifyIntro: (count: number) =>
    `Alfred führt ${plural(count, "den deklarierten Test", `die ${count} deklarierten Tests`)} dieser Funktionen nacheinander aus. Nichts zu tun: sie lesen nur und ändern nichts am Dienst.`,
  verifyIntroWrites: (count: number) =>
    `Alfred führt ${plural(count, "den deklarierten Test", `die ${count} deklarierten Tests`)} dieser Funktionen aus. Lesetests starten sofort. Für Schreibtests: ein Testziel angeben, dann „Schreibvorgänge starten“.`,
  verifyProgress: "Fortschritt",
  readsHint: "Beim Öffnen gestartet: sie ändern nichts am Dienst.",
  writesStartedHint: "Mit Ihrer Zustimmung gestartet, auf den angegebenen Zielen.",
  outputsHint: "Was die Funktion zurückgab, um den Fehler zu verstehen.",
  launchWrites: "Schreibvorgänge starten",
  progress: (passed: number, failed: number) => `Prüfung läuft: ${passed} bestanden, ${failed} fehlgeschlagen.`,
  result: (passed: number, failed: number, total: number) =>
    `${passed} bestanden, ${failed} fehlgeschlagen, von ${total} ${plural(total, "Test", "Tests")}.`,
  declared: (count: number) => `${count} ${plural(count, "Test", "Tests")} deklariert.`,
  readTests: "Lesetests",
  reads: "Lesevorgänge",
  writeTests: "Schreibtests",
  writes: "Schreibvorgänge",
  writesWarning:
    "Diese Tests ändern den Dienst: Sie laufen nur mit Ihrer Zustimmung. Geben Sie für jeden ein Testziel an (ein Wegwerf-Ticket oder eine Wegwerf-Nachricht).",
  targetFor: (target: string, test: string) => `${target} für „${test}“`,
};

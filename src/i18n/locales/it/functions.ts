import type { functions as reference } from "../fr/functions";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés de la rubrique `functions` en italien. Mêmes clés et arguments que `../fr/functions.ts`. */
export const functions: typeof reference = {
  jsonInvalid: (error: string) => `Inserisci un input JSON valido (${error}).`,
  tryTitle: (id: string) => `Prova «${id}»`,
  close: "Chiudi",
  run: "Esegui",
  realCall:
    "La chiamata è reale: la funzione gira con i suoi client e il suo database, e l’esecuzione finisce nel registro.",
  input: "Input (JSON)",
  inputPrefilled: "Precompilato secondo lo schema di input della funzione.",
  inputUndescribed: "La funzione non descrive il suo input.",
  running: "Esecuzione in corso…",
  output: "Output",
  noOutput: "(nessun output)",
  runFailed: "Esecuzione non riuscita",
  error: "Errore",
  blockedMissing: "Funzione non ancora scritta.",
  blockedBroken: "La funzione non compila.",
  badges: {
    running: "In corso",
    passed: "Riuscito",
    failed: "Non riuscito",
    skipped: "Saltato",
    waiting: "In attesa",
  },
  outputReceived: "Output ricevuto",
  launchWritesTitle: (count: number) => `Avviare ${count} test di scrittura?`,
  launchWritesMessage:
    "Questi test modificano davvero il servizio (creazione, commento, cambio di stato…), sulle destinazioni che hai indicato. Partono una sola volta, adesso.",
  launch: "Avvia",
  verifyTitle: (module: string) => `Verifica le funzioni di ${module}`,
  verifyIntro: (count: number) =>
    `Alfred esegue ${plural(count, "il test dichiarato", `i ${count} test dichiarati`)} da queste funzioni, uno dopo l’altro. Niente da fare: leggono soltanto, non cambiano nulla nel servizio.`,
  verifyIntroWrites: (count: number) =>
    `Alfred esegue ${plural(count, "il test dichiarato", `i ${count} test dichiarati`)} da queste funzioni. Le letture partono subito. Per le scritture: indicare un obiettivo di test, poi « Avvia le scritture ».`,
  verifyProgress: "Avanzamento",
  readsHint: "Avviate all’apertura: non cambiano nulla nel servizio.",
  writesStartedHint: "Avviate con il suo consenso, sugli obiettivi indicati.",
  outputsHint: "Ciò che la funzione ha restituito, per capire l’errore.",
  launchWrites: "Avvia le scritture",
  progress: (passed: number, failed: number) =>
    `Verifica in corso: ${passed} ${plural(passed, "riuscito", "riusciti")}, ${failed} non ${plural(failed, "riuscito", "riusciti")}.`,
  result: (passed: number, failed: number, total: number) =>
    `${passed} ${plural(passed, "riuscito", "riusciti")}, ${failed} non ${plural(failed, "riuscito", "riusciti")}, su ${total} test.`,
  declared: (count: number) => `${count} test ${plural(count, "dichiarato", "dichiarati")}.`,
  readTests: "Test di lettura",
  reads: "Letture",
  writeTests: "Test di scrittura",
  writes: "Scritture",
  writesWarning:
    "Questi test modificano il servizio: partono solo con il tuo consenso. Indica per ciascuno una destinazione di prova (un ticket o un messaggio usa e getta).",
  targetFor: (target: string, test: string) => `${target} per «${test}»`,
};

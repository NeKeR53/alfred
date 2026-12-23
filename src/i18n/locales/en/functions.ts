import type { functions as reference } from "../fr/functions";

const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/** Libellés de la rubrique `functions` en anglais. Mêmes clés et arguments que `../fr/functions.ts`. */
export const functions: typeof reference = {
  jsonInvalid: (error: string) => `Enter a valid JSON input (${error}).`,
  tryTitle: (id: string) => `Try “${id}”`,
  close: "Close",
  run: "Run",
  realCall: "The call is real: the function runs with its clients and its database, and the run is logged.",
  input: "Input (JSON)",
  inputPrefilled: "Prefilled from the function’s input schema.",
  inputUndescribed: "The function does not describe its input.",
  running: "Running…",
  output: "Output",
  noOutput: "(no output)",
  runFailed: "The run failed",
  error: "Error",
  blockedMissing: "Function not written yet.",
  blockedBroken: "The function does not compile.",
  badges: {
    running: "Running",
    passed: "Passed",
    failed: "Failed",
    skipped: "Skipped",
    waiting: "Waiting",
  },
  outputReceived: "Output received",
  launchWritesTitle: (count: number) => `Run ${count} write ${plural(count, "test", "tests")}?`,
  launchWritesMessage:
    "These tests really change the service (creation, comment, status change…), on the targets you entered. They run only once, now.",
  launch: "Run",
  verifyTitle: (module: string) => `Check the functions of ${module}`,
  verifyIntro: (count: number) =>
    `Alfred runs the ${count} ${plural(count, "test", "tests")} declared by these functions, one after the other. Nothing to do: they only read, nothing changes in the service.`,
  verifyIntroWrites: (count: number) =>
    `Alfred runs the ${count} ${plural(count, "test", "tests")} declared by these functions. Reads start at once. For writes: enter a test target, then “Run the writes”.`,
  verifyProgress: "Progress",
  readsHint: "Started when the window opens: they change nothing in the service.",
  writesStartedHint: "Run with your approval, on the targets you entered.",
  outputsHint: "What the function returned, to understand the failure.",
  launchWrites: "Run the writes",
  progress: (passed: number, failed: number) => `Checking: ${passed} passed, ${failed} failed.`,
  result: (passed: number, failed: number, total: number) =>
    `${passed} passed, ${failed} failed, out of ${total} ${plural(total, "test", "tests")}.`,
  declared: (count: number) => `${count} ${plural(count, "test", "tests")} declared.`,
  readTests: "Read tests",
  reads: "Reads",
  writeTests: "Write tests",
  writes: "Writes",
  writesWarning:
    "These tests change the service: they only run with your approval. Enter a test target for each one (a disposable ticket or message).",
  targetFor: (target: string, test: string) => `${target} for “${test}”`,
};

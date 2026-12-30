/** Les appels de `functions` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  functionsCall: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("functions.call", ...args),
  functionsRunTest: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("functions.runTest", ...args),
  functionsTests: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("functions.tests", ...args),
};

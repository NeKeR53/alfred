/** Les appels de `background` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  backgroundSet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("background.set", ...args),
  backgroundSettings: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("background.settings", ...args),
};

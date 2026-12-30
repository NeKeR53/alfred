/** Les appels de `activity` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  teamSyncRun: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("teamSync.run", ...args),
};

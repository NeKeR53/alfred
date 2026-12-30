/** Les appels de `teamSync` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  teamSyncStatuses: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("teamSync.statuses", ...args),
};

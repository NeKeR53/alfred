/** Les appels de `journal` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  journalList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("journal.list", ...args),
  journalRecentRuns: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("journal.recentRuns", ...args),
};

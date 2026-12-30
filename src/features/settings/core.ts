/** Les appels de `settings` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  backupsSetSettings: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("backups.setSettings", ...args),
  backupsSettings: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("backups.settings", ...args),
};

/** Les appels de `navigation` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke, openPageWindow } from "../../lib/native";

export const core = {
  spaceHistory: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("space.history", ...args),
  spaceRestoreFile: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("space.restoreFile", ...args),
  spaceDeletePage: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("space.deletePage", ...args),
  spaceUpdateLayout: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("space.updateLayout", ...args),
  openPageWindow: (...args: Parameters<typeof openPageWindow>) => openPageWindow(...args),
};

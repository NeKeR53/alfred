/** Les appels de `space` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke, onNativeEvent } from "../../lib/native";

export const core = {
  backupsCreate: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("backups.create", ...args),
  backupsDelete: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("backups.delete", ...args),
  backupsExportModule: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("backups.exportModule", ...args),
  backupsImportModule: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("backups.importModule", ...args),
  backupsList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("backups.list", ...args),
  backupsRestore: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("backups.restore", ...args),
  backupsSetSettings: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("backups.setSettings", ...args),
  backupsSettings: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("backups.settings", ...args),
  filesReveal: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.reveal", ...args),
  jobsList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("jobs.list", ...args),
  modelsSetSource: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("models.setSource", ...args),
  modelsSource: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("models.source", ...args),
  spaceRestoreFile: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("space.restoreFile", ...args),
  spaceUpdateLayout: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("space.updateLayout", ...args),
  spacesRename: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("spaces.rename", ...args),
  spacesTrash: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("spaces.trash", ...args),
  themesExport: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("themes.export", ...args),
  themesRead: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("themes.read", ...args),
};

export const coreEvents = {
  backupsChanged: (handler: (payload: unknown) => void) => onNativeEvent("backups:changed", handler),
};

/** Nom choisi par l’appelant (commande qui dépend d’une donnée). */
export { invoke as callCore, onNativeEvent as onCoreEvent } from "../../lib/native";

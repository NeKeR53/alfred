/** Réglages, thèmes, politique des mises à jour. */

import { invoke, onNativeEvent } from "../../lib/native";

export const settingsCore = {
  settingsSet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("settings.set", ...args),
  settingsGetMany: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("settings.getMany", ...args),
  themesList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("themes.list", ...args),
  themesSave: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("themes.save", ...args),
  themesDelete: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("themes.delete", ...args),
  settingsGet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("settings.get", ...args),
  updatePolicyGet: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("updatePolicy.get", ...args),
  updatePolicySet: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("updatePolicy.set", ...args),
  onUpdatePolicyChanged: (handler: (payload: unknown) => void) => onNativeEvent("updatePolicy:changed", handler),
  filesSaveCopy: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.saveCopy", ...args),
};

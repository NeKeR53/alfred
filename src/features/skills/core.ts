/** Les appels de `skills` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke, onNativeEvent } from "../../lib/native";

export const core = {
  skillsApmAcceptUpdate: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.acceptUpdate", ...args),
  skillsApmAddMarketplace: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.addMarketplace", ...args),
  skillsApmCancel: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.cancel", ...args),
  skillsApmCheckUpdates: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.checkUpdates", ...args),
  skillsApmDeleteToken: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.deleteToken", ...args),
  skillsApmInstall: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.install", ...args),
  skillsApmMarketplaces: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.marketplaces", ...args),
  skillsApmRemoveMarketplace: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.removeMarketplace", ...args),
  skillsApmRollback: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.rollback", ...args),
  skillsApmSetPath: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.setPath", ...args),
  skillsApmSetToken: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.setToken", ...args),
  skillsApmSetup: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("skillsApm.setup", ...args),
  skillsApmStatus: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.status", ...args),
  skillsCreateModule: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skills.createModule", ...args),
  skillsImport: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("skills.import", ...args),
  skillsList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("skills.list", ...args),
  skillsRead: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("skills.read", ...args),
  skillsRemove: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("skills.remove", ...args),
  skillsSetActive: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skills.setActive", ...args),
  skillsSetLocalActive: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skills.setLocalActive", ...args),
};

export const coreEvents = {
  skillsChanged: (handler: (payload: unknown) => void) => onNativeEvent("skills:changed", handler),
  spaceSwitched: (handler: (payload: unknown) => void) => onNativeEvent("space:switched", handler),
};

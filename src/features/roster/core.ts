/** Les appels de `roster` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke, onNativeEvent } from "../../lib/native";

export const core = {
  agentsServers: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.servers", ...args),
  automationsList: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.list", ...args),
  learnedJournal: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("learned.journal", ...args),
  rosterFoldersCheck: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("roster.folders.check", ...args),
  rosterFoldersList: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("roster.folders.list", ...args),
  rosterLateralClaim: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("roster.lateral.claim", ...args),
  rosterLateralDelivered: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("roster.lateral.delivered", ...args),
  rosterList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.list", ...args),
  rosterPreviewLook: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("roster.previewLook", ...args),
  rosterRemove: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.remove", ...args),
  rosterRestore: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.restore", ...args),
  rosterSave: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.save", ...args),
  rosterSetLook: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.setLook", ...args),
  rosterTraces: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.traces", ...args),
  skillsList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("skills.list", ...args),
};

export const coreEvents = {
  agentLateral: (handler: (payload: unknown) => void) => onNativeEvent("agent:lateral", handler),
  rosterChanged: (handler: (payload: unknown) => void) => onNativeEvent("roster:changed", handler),
};

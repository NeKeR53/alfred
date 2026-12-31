/** Espace ouvert, application et profil créateur. */

import { holdUntilSpaceReopened, invoke, onNativeEvent } from "../../lib/native";

export const spaceCore = {
  spaceUpdateLayout: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("space.updateLayout", ...args),
  onEvent: (event: string, handler: (payload: unknown) => void) => onNativeEvent(event, handler),
  spaceSnapshot: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("space.snapshot", ...args),
  creatorAccess: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("creator.access", ...args),
  appInfo: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("app.info", ...args),
  holdUntilSpaceReopened: (...args: Parameters<typeof holdUntilSpaceReopened>) => holdUntilSpaceReopened(...args),
  spaceRestore: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("space.restore", ...args),
  dbApplyMigrations: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("db.applyMigrations", ...args),
  spaceOpen: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("space.open", ...args),
  spaceClose: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("space.close", ...args),
  creatorCheck: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("creator.check", ...args),
  onSpaceChanged: (handler: (payload: unknown) => void) => onNativeEvent("space:changed", handler),
  onSpaceSwitched: (handler: (payload: unknown) => void) => onNativeEvent("space:switched", handler),
  onExamplesChanged: (handler: (payload: unknown) => void) => onNativeEvent("examples:changed", handler),
  onClientsChanged: (handler: (payload: unknown) => void) => onNativeEvent("clients:changed", handler),
  onCreatorAccess: (handler: (payload: unknown) => void) => onNativeEvent("creator:access", handler),
};

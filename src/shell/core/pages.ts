/** Pages des modules : fonctions, états, journal, compteurs et entrées du menu. */

import { invoke, onNativeEvent } from "../../lib/native";

export const pagesCore = {
  functionsCall: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("functions.call", ...args),
  onFoldersChanged: (handler: (payload: unknown) => void) => onNativeEvent("folders:changed", handler),
  onSpaceDataChanged: (handler: (payload: unknown) => void) => onNativeEvent("space:dataChanged", handler),
  badgesList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("badges.list", ...args),
  onBadgesChanged: (handler: (payload: unknown) => void) => onNativeEvent("badges:changed", handler),
  examplesSet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("examples.set", ...args),
  pagesFrameKey: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pages.frameKey", ...args),
  statesUnsubscribe: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("states.unsubscribe", ...args),
  statesRenew: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("states.renew", ...args),
  statesRevisit: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("states.revisit", ...args),
  statesFeed: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("states.feed", ...args),
  statesWritten: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("states.written", ...args),
  functionsExample: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("functions.example", ...args),
  journalRecord: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("journal.record", ...args),
  hostCommand: <Result = unknown>(command: string, args: Record<string, unknown>) => invoke<Result>(command, args),
  menuZonesList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("menuZones.list", ...args),
  onMenuZonesChanged: (handler: (payload: unknown) => void) => onNativeEvent("menuZones:changed", handler),
  menuZonesReorder: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("menuZones.reorder", ...args),
};

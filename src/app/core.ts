/** Demandes et événements que seule la fenêtre principale traite. */

import { catchUpRequests, invoke, noteRequest, notifySystem, onNativeEvent } from "../lib/native";

export const appCore = {
  restart: async () => {
    const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
    await tauriInvoke("alfred_restart");
  },
  uiResolve: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.resolve", ...args),
  uiClaim: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.claim", ...args),
  catchUpRequests: (...args: Parameters<typeof catchUpRequests>) => catchUpRequests(...args),
  onFunctionCall: (handler: (payload: unknown) => void) => onNativeEvent("function:call", handler),
  onAgentCode: (handler: (payload: unknown) => void) => onNativeEvent("agent:code", handler),
  onAgentCodeCancel: (handler: (payload: unknown) => void) => onNativeEvent("agent:codeCancel", handler),
  onFunctionCancel: (handler: (payload: unknown) => void) => onNativeEvent("function:cancel", handler),
  onAgentTheme: (handler: (payload: unknown) => void) => onNativeEvent("agent:theme", handler),
  onAgentView: (handler: (payload: unknown) => void) => onNativeEvent("agent:view", handler),
  onStatesChanged: (handler: (payload: unknown) => void) => onNativeEvent("states:changed", handler),
  onAgentFrameErrors: (handler: (payload: unknown) => void) => onNativeEvent("agent:frameErrors", handler),
  onAgentPageLogs: (handler: (payload: unknown) => void) => onNativeEvent("agent:pageLogs", handler),
  onAgentPageSnapshot: (handler: (payload: unknown) => void) => onNativeEvent("agent:pageSnapshot", handler),
  onAgentPageScreenshot: (handler: (payload: unknown) => void) => onNativeEvent("agent:pageScreenshot", handler),
  onAgentPagePress: (handler: (payload: unknown) => void) => onNativeEvent("agent:pagePress", handler),
  onAgentPageReview: (handler: (payload: unknown) => void) => onNativeEvent("agent:pageReview", handler),
  onAgentNotice: (handler: (payload: unknown) => void) => onNativeEvent("agent:notice", handler),
  onAppUpdated: (handler: (payload: unknown) => void) => onNativeEvent("app:updated", handler),
  onModuleNotify: (handler: (payload: unknown) => void) => onNativeEvent("module:notify", handler),
  notifySystem: (...args: Parameters<typeof notifySystem>) => notifySystem(...args),
  onJobsFinished: (handler: (payload: unknown) => void) => onNativeEvent("jobs:finished", handler),
  onPermissionAsk: (handler: (payload: unknown) => void) => onNativeEvent("permission:ask", handler),
  uiWaiting: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.waiting", ...args),
  noteRequest: (...args: Parameters<typeof noteRequest>) => noteRequest(...args),
  onUiResolved: (handler: (payload: unknown) => void) => onNativeEvent("ui:resolved", handler),
};

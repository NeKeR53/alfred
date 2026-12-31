/** Les appels de `agent` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke, onNativeEvent, openLink, toError } from "../../lib/native";

export const core = {
  agentModulesBind: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agentModules.bind", ...args),
  agentPagesAuthorize: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agentPages.authorize", ...args),
  agentPagesGuide: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agentPages.guide", ...args),
  agentPagesInherit: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agentPages.inherit", ...args),
  agentPagesPrepare: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agentPages.prepare", ...args),
  agentWorkspaceOpenEditor: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agentWorkspace.openEditor", ...args),
  agentWorkspaceOpenExplorer: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agentWorkspace.openExplorer", ...args),
  agentsAnswer: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.answer", ...args),
  agentsCancel: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.cancel", ...args),
  agentsClose: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.close", ...args),
  agentsCoordinatorSet: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.coordinator.set", ...args),
  agentsMockupGateSaid: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.mockupGate.said", ...args),
  agentsModels: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.models", ...args),
  agentsProbe: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.probe", ...args),
  agentsSend: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.send", ...args),
  agentsSkills: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.skills", ...args),
  agentsStart: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.start", ...args),
  agentsSteer: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.steer", ...args),
  agentsStopTask: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.stopTask", ...args),
  agentsTaskCourse: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.taskCourse", ...args),
  agentsTaskList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("agents.taskList", ...args),
  agentsTaskOutput: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.taskOutput", ...args),
  agentsTasksAttach: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.tasks.attach", ...args),
  agentsTasksClaim: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.tasks.claim", ...args),
  agentsTasksDefer: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.tasks.defer", ...args),
  agentsTasksFollowUp: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.tasks.followUp", ...args),
  agentsTasksReport: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.tasks.report", ...args),
  agentsTasksStop: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.tasks.stop", ...args),
  agentsWatchesCancel: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.watches.cancel", ...args),
  agentsWatchesCancelConversation: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.watches.cancelConversation", ...args),
  agentsWatchesDelivered: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.watches.delivered", ...args),
  agentsWatchesList: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.watches.list", ...args),
  agentsWatchesPending: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("agents.watches.pending", ...args),
  automationsStop: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.stop", ...args),
  composerReferences: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("composer.references", ...args),
  conversationsDelete: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("conversations.delete", ...args),
  conversationsGet: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("conversations.get", ...args),
  conversationsList: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("conversations.list", ...args),
  conversationsSave: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("conversations.save", ...args),
  conversationsTidy: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("conversations.tidy", ...args),
  filesOpen: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.open", ...args),
  filesRead: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.read", ...args),
  filesReadImage: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.readImage", ...args),
  filesSaveCopy: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.saveCopy", ...args),
  filesSaveExchange: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("files.saveExchange", ...args),
  filesStat: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.stat", ...args),
  filesStatMany: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.statMany", ...args),
  frameAgentsAuthorize: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.agents.authorize", ...args),
  frameAgentsDefine: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.agents.define", ...args),
  frameAgentsMine: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.agents.mine", ...args),
  frameAgentsOwns: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.agents.owns", ...args),
  frameFoldersGrantPicked: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.folders.grantPicked", ...args),
  journalRecord: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("journal.record", ...args),
  moduleAgentConsent: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("moduleAgent.consent", ...args),
  moduleAgentRevoke: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("moduleAgent.revoke", ...args),
  moduleAgentSet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("moduleAgent.set", ...args),
  moduleAgentStatus: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("moduleAgent.status", ...args),
  pageBrief: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("page.brief", ...args),
  pillReport: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.report", ...args),
  pillSeen: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.seen", ...args),
  pillSettled: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.settled", ...args),
  pillTyped: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.typed", ...args),
  pillTypedSent: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.typed.sent", ...args),
  pillWithdraw: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.withdraw", ...args),
  rosterBind: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.bind", ...args),
  rosterNotebook: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.notebook", ...args),
  rosterPanel: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.panel", ...args),
  rosterSave: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.save", ...args),
  rosterSessionBrief: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("roster.session.brief", ...args),
  rosterSessionClose: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("roster.session.close", ...args),
  settingsGet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("settings.get", ...args),
  settingsGetMany: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("settings.getMany", ...args),
  settingsSet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("settings.set", ...args),
  spaceTurnChanges: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("space.turnChanges", ...args),
  spaceTurnEnd: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("space.turnEnd", ...args),
  spaceTurnStart: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("space.turnStart", ...args),
  spaceUndoTurn: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("space.undoTurn", ...args),
  uiClaim: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.claim", ...args),
  uiResolve: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.resolve", ...args),
  uiWaiting: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.waiting", ...args),
  toError: (...args: Parameters<typeof toError>) => toError(...args),
  openLink: (...args: Parameters<typeof openLink>) => openLink(...args),
};

export const coreEvents = {
  agentCoordinator: (handler: (payload: unknown) => void) => onNativeEvent("agent:coordinator", handler),
  agentEvent: (handler: (payload: unknown) => void) => onNativeEvent("agent:event", handler),
  agentFreshStart: (handler: (payload: unknown) => void) => onNativeEvent("agent:fresh-start", handler),
  agentNotify: (handler: (payload: unknown) => void) => onNativeEvent("agent:notify", handler),
  agentTasks: (handler: (payload: unknown) => void) => onNativeEvent("agent:tasks", handler),
  agentWatches: (handler: (payload: unknown) => void) => onNativeEvent("agent:watches", handler),
  appConversation: (handler: (payload: unknown) => void) => onNativeEvent("app:conversation", handler),
  pillActivities: (handler: (payload: unknown) => void) => onNativeEvent("pill:activities", handler),
  pillContentsRead: (handler: (payload: unknown) => void) => onNativeEvent("pill:contentsRead", handler),
  pillTold: (handler: (payload: unknown) => void) => onNativeEvent("pill:told", handler),
  rosterChanged: (handler: (payload: unknown) => void) => onNativeEvent("roster:changed", handler),
  settingsChanged: (handler: (payload: unknown) => void) => onNativeEvent("settings:changed", handler),
};

/** Nom choisi par l’appelant (événement qui dépend d’une donnée). */
export { onNativeEvent as onCoreEvent } from "../../lib/native";

/*
 * La fenêtre Tauri : chargée à la demande, et seulement dans l’application (un navigateur n’en a pas).
 */

/** Vue de la fenêtre : le glisser-déposer de fichiers sur la saisie. */
export async function currentWebview() {
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview();
}

/** Événements d’une fenêtre à l’autre : à toutes, à une seule, et ceux adressés à celle-ci. */
export async function windowEvents() {
  const { emit, emitTo } = await import("@tauri-apps/api/event");
  const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  const current = getCurrentWebviewWindow();
  return { emit, emitTo, listen: current.listen.bind(current) };
}

export async function windowLabel(): Promise<string> {
  return (await import("@tauri-apps/api/webviewWindow")).getCurrentWebviewWindow().label;
}

export async function showMainWindow() {
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  await tauriInvoke("alfred_show_main_window");
}

export async function showAgentsWindow() {
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  await tauriInvoke("alfred_open_agents_window");
}

/** Ouvre une session dont les événements arrivent à `deliver` par un `Channel` qui lui est propre. */
export async function spawnAgentSession<Event, Opened>(
  args: Record<string, unknown>,
  deliver: (event: Event) => void,
): Promise<Opened> {
  const { Channel, invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  const channel = new Channel<Event>();
  channel.onmessage = deliver;
  return tauriInvoke<Opened>("alfred_agent_spawn", { args, onEvent: channel });
}

/** Module de notifications du système (`tauri-plugin-notification`, permission `notification:default`). */
export async function systemNotifications() {
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  return {
    granted: () => tauriInvoke<boolean | null>("plugin:notification|is_permission_granted"),
    request: () => tauriInvoke<string>("plugin:notification|request_permission"),
    notify: (options: { title: string; body?: string }) => tauriInvoke("plugin:notification|notify", { options }),
  };
}

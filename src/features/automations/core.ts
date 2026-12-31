import type { AutomationAction, AutomationSupervision, AutomationTrigger } from "../../lib/automationTypes";
import { invoke, onNativeEvent } from "../../lib/native";

export type {
  AutomationAction,
  AutomationFunction,
  AutomationItem,
  AutomationReview,
  AutomationStep,
  AutomationSupervision,
  AutomationsList,
  AutomationTrigger,
  CalendarTrigger,
  DoneStatus,
  StepAgent,
  StepAsk,
} from "../../lib/automationTypes";

/** État déclaré par un module, qu’une automatisation peut suivre (`states.catalog`). */
export interface DeclaredState {
  name: string;
  module: string;
  description: string;
  params: string[];
}

export async function listDeclaredStates(): Promise<DeclaredState[]> {
  return (await invoke<{ states: DeclaredState[] }>("states.catalog")).states;
}

/** Capacités d’Alfred qu’une étape appelle sans script (A-22, `CAPABILITIES` du cœur). */
export const STEP_CAPABILITIES = ["ai.decide", "ai.oneShot", "shell.notify"] as const;

/** Attente maximale d’une réponse (`MAX_ASK_MINUTES` du cœur) : un jour. */
export const MAX_ASK_MINUTES = 24 * 60;

export interface AutomationDraft {
  id?: string;
  name: string;
  action: AutomationAction;
  trigger: AutomationTrigger;
  enabled: boolean;
  owner?: string | null;
  supervision?: AutomationSupervision;
}

/** `stopped` : l’utilisateur a arrêté le passage. */
export type RunResult = { ok: true; output: unknown; stopped?: boolean } | { ok: false; error: string };

export const saveAutomation = (draft: AutomationDraft) => invoke<{ id: string }>("automations.save", { ...draft });
export const newAutomationScript = (name: string, runtime: "python" | "ts") =>
  invoke<{ reference: string; file: string }>("automations.newScript", { name, runtime });

export const core = {
  automationsAgentScope: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.agentScope", ...args),
  automationsList: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.list", ...args),
  automationsRemove: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.remove", ...args),
  automationsReport: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.report", ...args),
  automationsRotate: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.rotate", ...args),
  automationsRunNow: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.runNow", ...args),
  automationsSecret: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.secret", ...args),
  automationsSeen: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.seen", ...args),
  automationsSetEnabled: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.setEnabled", ...args),
  automationsStop: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.stop", ...args),
  automationsStoppedNotice: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("automations.stoppedNotice", ...args),
  filesOpen: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.open", ...args),
  schedulesList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("schedules.list", ...args),
  schedulesRunNow: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("schedules.runNow", ...args),
  schedulesSetEnabled: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("schedules.setEnabled", ...args),
  schedulesStop: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("schedules.stop", ...args),
  uiClaim: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.claim", ...args),
  uiIdle: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.idle", ...args),
  uiResolve: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.resolve", ...args),
  uiRunning: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.running", ...args),
  uiWaiting: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.waiting", ...args),
  webhooksList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("webhooks.list", ...args),
  webhooksRotate: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("webhooks.rotate", ...args),
  webhooksSecret: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("webhooks.secret", ...args),
};

export const coreEvents = {
  automationAlert: (handler: (payload: unknown) => void) => onNativeEvent("automation:alert", handler),
  automationStop: (handler: (payload: unknown) => void) => onNativeEvent("automation:stop", handler),
  spaceChanged: (handler: (payload: unknown) => void) => onNativeEvent("space:changed", handler),
};

/** Nom choisi par l’appelant (événement qui dépend d’une donnée). */
export { onNativeEvent as onCoreEvent } from "../../lib/native";

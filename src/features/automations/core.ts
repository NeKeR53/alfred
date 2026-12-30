import { messages } from "../../i18n";
import { intlLocale, localDateTime } from "../../i18n/format";
import { cronDays, cronTime } from "../../lib/cronTime";
import { invoke, onNativeEvent } from "../../lib/native";
import { useShell } from "../../shell/store";

/** Déclencheur d’une automatisation (voir docs/automatisations.md). */
export type AutomationTrigger =
  | { kind: "cron"; cron: string }
  | { kind: "webhook" }
  | { kind: "script" }
  /** Un état partagé change (`docs/lectures-partagees.md`) : « module/etat », ses paramètres, son compte. */
  | { kind: "state"; state: string; params?: Record<string, unknown>; instance?: string }
  /** En continu (A-35) : l’action repart dès qu’elle finit, tant qu’Alfred est ouvert. */
  | { kind: "continuous" }
  /** Une seule fois (A-37) : `at`, l’instant rangé par le cœur. */
  | { kind: "once"; at: string; lateMinutes?: number }
  | CalendarTrigger;

/** Selon l’agenda (A-38) : `source` est un script gardé d’un agent qui rend les rendez-vous. */
export interface CalendarTrigger {
  kind: "calendar";
  source: string;
  on?: "time" | "change";
  minutes?: number;
  anchor?: "start" | "end";
  event?: string;
  title?: string;
  withGuests?: boolean;
  allDay?: boolean;
  lateMinutes?: number;
}

/** Issue d’une automatisation « Faite ». */
export type DoneStatus = "ok" | "error" | "stopped" | "dropped" | "cancelled" | "running";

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

type AutomationStatus = "active" | "paused" | "invalid" | "done";

/** Capacités d’Alfred qu’une étape appelle sans script (A-22, `CAPABILITIES` du cœur). */
export const STEP_CAPABILITIES = ["ai.decide", "ai.oneShot", "shell.notify"] as const;

/** Ancienne forme (avant A-36), lue mais jamais lancée : l’étape agent. */
export interface StepAgent {
  id?: string;
  instruction: string;
  maxMinutes: number;
  conversation?: string;
  page?: { reference: string; document?: { id: string; title?: string } };
}

/**
 * Étape « Demander à l’utilisateur » (A-30) : la carte de la pastille (question de 120 caractères au plus, choix
 * courts, « Montre-moi » avec un contenu), puis l’attente de la réponse au plus `maxMinutes`. La sortie de l’étape
 * est `{ answer, choice }` (`choice` : rang du choix, à partir de 1).
 */
export interface StepAsk {
  question: string;
  choices: string[];
  show?: { label: string; body: string };
  maxMinutes: number;
}

/** Attente maximale d’une réponse (`MAX_ASK_MINUTES` du cœur) : un jour. */
export const MAX_ASK_MINUTES = 24 * 60;

/**
 * Une étape : une fonction (`function`), une capacité d’Alfred (`capability`), une question à l’utilisateur (`ask`)
 * . `agent` : ancienne forme (avant A-36), lue seulement.
 */
export interface AutomationStep {
  /** `module/fonction`. */
  function?: string;
  capability?: string;
  ask?: StepAsk;
  agent?: StepAgent;
  input: Record<string, unknown>;
  instance?: string;
  /** L’étape ne part que si cette comparaison est vraie (« $prev.total > 0 »). */
  when?: string;
  /** Après l’étape, le passage s’arrête si cette comparaison est vraie. */
  stopIf?: string;
  onError?: "stop" | "continue";
}

export type AutomationAction =
  | { kind: "steps"; steps: AutomationStep[] }
  | { kind: "script"; function: string; input?: Record<string, unknown> }
  /** Ancienne forme (avant A-36), lue mais jamais lancée : l’action « agent ». */
  | {
      kind: "agent";
      instruction: string;
      maxMinutes: number;
      conversation?: string;
      page?: { reference: string; document?: { id: string; title?: string } };
    };

/** Revue régulière par l’agent responsable (A-29). */
export type AutomationReview = "never" | "daily" | "weekly";

/** Supervision par l’agent responsable (A-27 à A-32) ; un champ absent vaut sa valeur par défaut. */
export interface AutomationSupervision {
  /** « Confier les exceptions à <responsable> » : un échec, ou `exceptionIf` vraie, le lance avec le compte rendu. */
  exceptions?: boolean;
  exceptionIf?: string;
  review?: AutomationReview;
  /** « Me prévenir quand elle agit ». */
  notify?: boolean;
}

export interface AutomationItem {
  id: string;
  name: string;
  action: AutomationAction;
  /** L’action en clair : la fonction, « 3 étapes : … », « script … », « agent ». */
  summary: string;
  trigger: AutomationTrigger;
  enabled: boolean;
  status: AutomationStatus;
  problem: string | null;
  createdBy: "user" | "agent";
  running: boolean;
  /** En continu : depuis quand elle est à l’écoute ; `null` en pause ou en panne. */
  listeningSince?: string | null;
  lastRunAt: string | null;
  /** `stopped` : arrêté par l’utilisateur, ou coupé par la fermeture d’Alfred (AP-66). */
  lastStatus: "running" | "ok" | "error" | "stopped" | null;
  lastError: string | null;
  lastTrigger: string | null;
  /** Conversation du dernier passage agentique. */
  lastConversation: string | null;
  nextRunAt: string | null;
  /** Agenda (A-38) : le rendez-vous du prochain départ. */
  nextEvent?: { title: string; start: string } | null;
  /** Source d’agenda en panne depuis plus de 30 minutes. */
  sourceError?: string | null;
  /** Une fois ou rendez-vous précis : quand elle a été faite, et comment. */
  doneAt?: string | null;
  doneStatus?: DoneStatus | null;
  /** Ancienne forme (A-36) : elle ne part plus, `problem` dit pourquoi. */
  stopped?: boolean;
  /** Fichier du script, pour l’ouvrir. */
  scriptFile: string | null;
  url: string | null;
  /** Agent responsable en vigueur (A-27) : celui choisi, sinon l’auteur du script gardé, sinon Alfred. */
  owner?: string;
  /** Responsable choisi ; `null` : aucun choix. */
  ownerSet?: string | null;
  supervision?: AutomationSupervision;
  /** Un passage a échoué et l’utilisateur ne l’a pas encore vu (A-32). */
  unseenFailure?: boolean;
}

export interface AutomationFunction {
  reference: string;
  module: string;
  moduleName: string;
  id: string;
  description: string;
  runtime?: string;
  instances: Array<{ client: string; id: string; label: string }>;
}

export interface AutomationsList {
  automations: AutomationItem[];
  functions: AutomationFunction[];
  baseUrl: string | null;
}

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

/** « Chaque jour à 8:00 », « lun. – ven. à 8:00 » ; l’expression cron seulement pour un rythme plus riche. */
function cronLabel(cron: string): string {
  const t = messages().automations;
  const time = cronTime(cron)?.replace(/^0/, "");
  const days = cronDays(cron);
  if (time === undefined || days === undefined) return t.triggerCron(cron);
  return days ? t.triggerDays(days, time) : t.triggerDaily(time);
}

const longDate = localDateTime({ weekday: "long", day: "numeric", month: "long", hour: "numeric", minute: "2-digit" });

/** « 10 min », « 2 h », « 1 j » dans la langue de l’interface. */
function offsetLabel(minutes: number): string {
  const [value, unit] =
    minutes % 1440 === 0 ? [minutes / 1440, "day"] : minutes % 60 === 0 ? [minutes / 60, "hour"] : [minutes, "minute"];
  return new Intl.NumberFormat(intlLocale(), { style: "unit", unit, unitDisplay: "short" }).format(value);
}

/** « 10 min avant chaque réunion », « Quand un rendez-vous change ». */
function calendarRule(trigger: CalendarTrigger): string {
  const t = messages().automations.timed;
  if (trigger.on === "change") return t.onChange;
  const minutes = trigger.minutes ?? 0;
  const rule = t.rule(
    minutes,
    offsetLabel(Math.abs(minutes)),
    trigger.anchor === "end",
    trigger.withGuests === true,
    Boolean(trigger.event),
  );
  return trigger.title ? `${rule} · « ${trigger.title} »` : rule;
}

/** Le déclencheur, en clair. */
export function triggerLabel(trigger: AutomationTrigger): string {
  const t = messages().automations;
  switch (trigger.kind) {
    case "cron":
      return cronLabel(trigger.cron);
    case "webhook":
      return t.triggerWebhook;
    case "script":
      return t.triggerScript;
    case "continuous":
      return t.triggerContinuous;
    case "state": {
      const params = Object.entries(trigger.params ?? {})
        .map(([name, value]) => `${name} = ${typeof value === "string" ? value : JSON.stringify(value)}`)
        .join(", ");
      return t.triggerState(trigger.state, params);
    }
    case "once":
      return t.timed.once(longDate.format(new Date(trigger.at)));
    case "calendar":
      return calendarRule(trigger);
  }
}

/** Ce que lance une étape, en clair : la fonction, la capacité, la question ou l’agent. */
export function stepLabel(step: AutomationStep): string {
  const t = messages().automations;
  if (step.ask) return t.stepAskLabel;
  if (step.capability) return t.stepCapabilityLabel(step.capability);
  if (step.agent) {
    if (step.agent.page) return t.stepPageAgentLabel(pageTitleOf(step.agent.page.reference));
    return t.stepAgentLabel(step.agent.id ?? "Alfred");
  }
  return step.function ?? "";
}

/** L’action, en clair. */
export function actionLabel(action: AutomationAction): string {
  const t = messages().automations;
  switch (action.kind) {
    case "steps": {
      const only = action.steps[0];
      if (action.steps.length === 1 && only) return only.function ? t.actionFunction(only.function) : stepLabel(only);
      return t.actionSteps(action.steps.length, action.steps.map(stepLabel).join(" → "));
    }
    case "script":
      return t.actionScript(action.function);
    case "agent":
      return action.page
        ? t.actionPageAgent(pageTitleOf(action.page.reference), Boolean(action.conversation), action.maxMinutes)
        : t.actionAgent(Boolean(action.conversation), action.maxMinutes);
  }
}

/** Titre d’une page de l’espace ouvert (« module/page ») ; inconnue : sa référence. */
export function pageTitleOf(reference: string): string {
  const snapshot = useShell.getState().snapshot;
  const pages = snapshot?.sections.flatMap((section) => section.pages) ?? [];
  return pages.find((page) => page.reference === reference)?.title ?? reference;
}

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

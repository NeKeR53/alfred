import { messages } from "../../i18n";
import { invoke } from "../../lib/native";
import { useShell } from "../../shell/store";

/** Déclencheur d’une automatisation (voir docs/automatisations.md). */
export type AutomationTrigger =
  | { kind: "cron"; cron: string }
  | { kind: "webhook" }
  | { kind: "script" }
  /** Un état partagé change (`docs/lectures-partagees.md`) : « module/etat », ses paramètres, son compte. */
  | { kind: "state"; state: string; params?: Record<string, unknown>; instance?: string };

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

type AutomationStatus = "active" | "paused" | "toValidate" | "invalid";

/** Capacités d’Alfred qu’une étape appelle sans script (A-22, `CAPABILITIES` du cœur). */
export const STEP_CAPABILITIES = ["ai.decide", "ai.oneShot", "shell.notify"] as const;
export type StepCapability = (typeof STEP_CAPABILITIES)[number];

/** Agent que lance la dernière étape (A-21) : Alfred (sans `id`), un agent à fiche, ou l’agent d’une page. */
export interface StepAgent {
  id?: string;
  instruction: string;
  maxMinutes: number;
  /** Conversation existante de cet agent ; absente : une conversation neuve à chaque passage. */
  conversation?: string;
  page?: { reference: string; document?: { id: string; title?: string } };
}

/** Une étape : une fonction (`function`), une capacité d’Alfred (`capability`) ou un agent (`agent`, en dernier). */
export interface AutomationStep {
  /** `module/fonction`. */
  function?: string;
  capability?: string;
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
  | {
      kind: "agent";
      instruction: string;
      maxMinutes: number;
      /** Conversation existante qui reçoit chaque passage ; absente : une conversation neuve à chaque passage. */
      conversation?: string;
      /**
       * Agent d’une page (`module/page`) : il tourne réglé comme la page. Avec `conversation`, une conversation de
       * cette page ; sinon une conversation neuve de la page, sur `document` s’il est donné.
       */
      page?: { reference: string; document?: { id: string; title?: string } };
    };

/** Conversation de l’espace qu’une automatisation peut viser. */
export interface ConversationChoice {
  id: string;
  title: string;
  archived?: boolean;
  autonomy?: string;
  /** Agent à fiche de la conversation ; absent : Alfred. */
  agent?: string;
  /** Page qui tient la conversation (`agent` : avec l’agent de la page), et son document. */
  origin?: { reference: string; title: string; agent?: boolean; document?: { id: string; title: string } };
}

export const listConversations = () => invoke<ConversationChoice[]>("conversations.list");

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
  lastRunAt: string | null;
  lastStatus: "running" | "ok" | "error" | null;
  lastError: string | null;
  lastTrigger: string | null;
  /** Conversation du dernier passage agentique. */
  lastConversation: string | null;
  nextRunAt: string | null;
  /** Conversation existante visée par un agent : son titre, et pourquoi un passage échouerait. */
  target?: { id: string; title: string; problem: string | null } | null;
  /** Fichier du script, pour l’ouvrir. */
  scriptFile: string | null;
  url: string | null;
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
  maxAgentMinutes?: number;
}

export interface AutomationDraft {
  id?: string;
  name: string;
  action: AutomationAction;
  trigger: AutomationTrigger;
  enabled: boolean;
}

export type RunResult = { ok: true; output: unknown } | { ok: false; error: string };

export const saveAutomation = (draft: AutomationDraft) => invoke<{ id: string }>("automations.save", { ...draft });
export const newAutomationScript = (name: string, runtime: "python" | "ts") =>
  invoke<{ reference: string; file: string }>("automations.newScript", { name, runtime });

/** Le déclencheur, en clair. */
export function triggerLabel(trigger: AutomationTrigger): string {
  const t = messages().automations;
  switch (trigger.kind) {
    case "cron":
      return t.triggerCron(trigger.cron);
    case "webhook":
      return t.triggerWebhook;
    case "script":
      return t.triggerScript;
    case "state": {
      const params = Object.entries(trigger.params ?? {})
        .map(([name, value]) => `${name} = ${typeof value === "string" ? value : JSON.stringify(value)}`)
        .join(", ");
      return t.triggerState(trigger.state, params);
    }
  }
}

/** L’action, en clair. */
/** Ce que lance une étape, en clair : la fonction, la capacité ou l’agent. */
export function stepLabel(step: AutomationStep): string {
  const t = messages().automations;
  if (step.capability) return t.stepCapabilityLabel(step.capability);
  if (step.agent) {
    if (step.agent.page) return t.stepPageAgentLabel(pageTitleOf(step.agent.page.reference));
    return t.stepAgentLabel(step.agent.id ?? "Alfred");
  }
  return step.function ?? "";
}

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

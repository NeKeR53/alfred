import { messages } from "../../i18n";
import { cronDays, cronTime } from "../../lib/cronTime";
import { invoke } from "../../lib/native";
import { useShell } from "../../shell/store";

/** Déclencheur d’une automatisation (voir docs/automatisations.md). */
export type AutomationTrigger =
  | { kind: "cron"; cron: string }
  | { kind: "webhook" }
  | { kind: "script" }
  /** Un état partagé change (`docs/lectures-partagees.md`) : « module/etat », ses paramètres, son compte. */
  | { kind: "state"; state: string; params?: Record<string, unknown>; instance?: string }
  /** En continu (A-35) : l’action repart dès qu’elle finit, tant qu’Alfred est ouvert. */
  | { kind: "continuous" };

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

type AutomationStatus = "active" | "paused" | "invalid";

/** Capacités d’Alfred qu’une étape appelle sans script (A-22, `CAPABILITIES` du cœur). */
export const STEP_CAPABILITIES = ["ai.decide", "ai.oneShot", "shell.notify"] as const;

/** Agent que lance la dernière étape (A-21) : Alfred (sans `id`), un agent à fiche, ou l’agent d’une page. */
export interface StepAgent {
  id?: string;
  instruction: string;
  maxMinutes: number;
  /** Conversation existante de cet agent ; absente : une conversation neuve à chaque passage. */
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
 * ou un agent (`agent`, en dernier).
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

/** Sans les archives des fils (AP-122) : on n’écrit pas dans une archive. */
export const listConversations = async () =>
  (await invoke<Array<ConversationChoice & { archive?: unknown }>>("conversations.list")).filter(
    (choice) => !choice.archive,
  );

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
  /** Conversation existante visée par un agent : son titre, et pourquoi un passage échouerait. */
  target?: { id: string; title: string; problem: string | null } | null;
  /** Fichier du script, pour l’ouvrir. */
  scriptFile: string | null;
  url: string | null;
  /** Agent responsable en vigueur (A-27) : celui choisi, sinon l’agent lancé, sinon Alfred. */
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
  maxAgentMinutes?: number;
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

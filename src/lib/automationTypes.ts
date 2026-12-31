/** Formes d’une automatisation rendues par le cœur, lues par les agents comme par les automatisations. */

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

type AutomationStatus = "active" | "paused" | "invalid" | "done";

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

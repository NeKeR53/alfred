/** Contrat commun aux trois harnais (Claude Code, Codex, OpenCode) : mêmes événements, même session. */

export type Provider = "claude" | "codex" | "opencode";

export const PROVIDER_LABEL: Record<Provider, string> = {
  claude: "Claude Code",
  codex: "Codex",
  opencode: "OpenCode",
};

type SessionStatus = "connecting" | "ready" | "responding" | "idle" | "closed";
/**
 * État d’une activité. `cancelled` (« Arrêté »), comme dans OneApp : l’activité restée ouverte quand le tour s’est
 * terminé ou a été interrompu, sans résultat ni échec du CLI.
 */
export type ActivityStatus = "running" | "completed" | "failed" | "cancelled";
export type ActivityKind = "analysis" | "command" | "file" | "tool" | "search" | "agent";
export type ActivityAction = {
  type: "read" | "search" | "listFiles" | "edit";
  path?: string;
  query?: string;
  added?: number;
  removed?: number;
};

/** Demande d’accord de l’agent : une commande, une écriture ou un outil qui sort de ce qui lui est permis. */
export interface ApprovalRequest {
  id: string;
  title: string;
  /** Commande, chemins ou arguments concernés. */
  detail?: string;
  options: Array<{ id: string; label: string; kind: "allow" | "allowAlways" | "deny" }>;
  /** La pastille montre déjà cette carte : ni surimpression, ni notification du système. */
  inPill?: boolean;
}

export type HarnessEvent =
  | { type: "status"; status: SessionStatus }
  /**
   * Remise du message `clientId` (identifiant du tour), dite par le harnais : `received` (il l’a reçu), `processing`
   * (le modèle le traite).
   */
  | { type: "delivery"; clientId: string; state: "received" | "processing" }
  | {
      type: "message";
      itemId: string;
      content: string;
      /** Texte complet de fin de message : il remplace les fragments reçus. */
      replace?: boolean;
    }
  | {
      type: "activity";
      itemId: string;
      kind: ActivityKind;
      title: string;
      detail?: string;
      actions?: ActivityAction[];
      content?: string;
      images?: string[];
      files?: string[];
      status: ActivityStatus;
    }
  | { type: "activityDelta"; itemId: string; content: string }
  | { type: "approval"; request: ApprovalRequest }
  /** L’accord n’attend plus de réponse (tour annulé, réponse donnée ailleurs). */
  | { type: "approvalClosed"; id: string }
  /** Identifiant de la session dans le harnais, pour la reprendre plus tard. */
  | { type: "session"; sessionId: string }
  /** Modèle exact que le harnais déclare avoir lancé, à chaque changement (Claude Code). */
  | { type: "model"; model: string }
  | { type: "error"; message: string }
  /** Plan de l’agent, en entier à chaque mise à jour (`TodoWrite`, `update_plan`, `todowrite`) : il remplace le précédent. */
  | { type: "plan"; steps: PlanStep[] }
  /** Tâche de l’agent qui dure (commande de fond, sous-agent, commande en cours) : son état entier à chaque changement. */
  | ({ type: "task" } & AgentTask)
  /** Outil appelé par un sous-agent : il se montre dans sa tâche, jamais dans le fil. */
  | { type: "taskActivity"; taskId: string; activity: TaskActivity }
  /** Texte d’un sous-agent, sans son analyse : il se montre dans sa tâche, jamais dans le fil (AP-142). */
  | { type: "taskText"; taskId: string; itemId: string; content: string; replace?: boolean }
  /**
   * Jetons du tour (AP-17), tels que le harnais les rapporte : entrée (cache compris) et sortie. Seuls Claude Code et
   * Codex les envoient ; jamais estimés.
   */
  | { type: "usage"; input: number; output: number };

/** Fin de la sortie d’une commande et taille lue, à redonner pour attendre la suite. */
export type TaskOutput = { text: string; size: number };

/** Outil d’un sous-agent, tel que le harnais l’annonce. */
export type TaskActivity = Omit<Extract<HarnessEvent, { type: "activity" }>, "type">;

/**
 * Tâche de l’agent, suivie par Rust : commande lancée en arrière-plan, sous-agent, ou commande qui bloque la réponse
 * (`background` faux). `stoppable` : Alfred sait l’arrêter seule (toute tâche de Claude Code, un sous-agent de Codex ou
 * d’OpenCode).
 */
export interface AgentTask {
  taskId: string;
  kind: "command" | "agent";
  title: string;
  background: boolean;
  status: "running" | "completed" | "failed" | "stopped";
  /** Début et fin, en millisecondes depuis l’époque Unix. */
  startedAt: number;
  endedAt?: number;
  stoppable: boolean;
  /** Vrai si la sortie se lit pendant que la tâche tourne (`HarnessSession.taskOutput`). */
  output?: boolean;
  /** Mission donnée au sous-agent, ou commande lancée. */
  detail?: string;
  /** Compte rendu du sous-agent, ou fin de la sortie d’une commande finie. */
  result?: string;
  /** Activité du fil qui a lancé la tâche : elle porte la commande et sa sortie. */
  itemId?: string;
}

/** Étape du plan de l’agent. */
export interface PlanStep {
  text: string;
  status: "pending" | "inProgress" | "completed";
}

/** Fichier joint remis au CLI avec le message. */
export type InputFile = { path: string; name: string; mimeType?: string };

/**
 * Liberté d’action de l’agent : `ask` (libre dans ses dossiers, accord ailleurs), `auto` (mode complet : ne demande
 * jamais), `strict` (accord à chaque écriture et chaque commande), `workspace` (mode espace de travail : n’agit que
 * dans son dossier de travail, sans demande ; ce qui en sortirait est refusé).
 */
export type Autonomy = "ask" | "auto" | "strict" | "workspace";

/**
 * Sort des commandes de fond qui meurent avec la session (AP-151). `lost` : l’utilisateur n’a rien demandé, l’agent
 * sera relancé ; `drop` : il les a arrêtées ; `later` : la relance attend la réouverture de l’espace ou d’Alfred.
 */
export type TaskFate = "lost" | "drop" | "later";

export interface HarnessSession {
  readonly sessionId?: string;
  send(message: string, files?: readonly InputFile[], clientId?: string): Promise<void>;
  /** Oriente la réponse en cours, quand le harnais le permet. */
  steer?(message: string, files?: readonly InputFile[], clientId?: string): Promise<void>;
  /** Répond à une demande d’accord. */
  answer(approvalId: string, optionId: string): Promise<void>;
  /** Arrête une seule tâche de l’agent (`AgentTask.stoppable`), quand le harnais le permet. */
  stopTask?(taskId: string): Promise<void>;
  /** Fin de la sortie d’une commande de fond (`AgentTask.output`) ; avec `known`, dès que sa taille a changé. */
  taskOutput?(taskId: string, known?: number): Promise<TaskOutput>;
  /**
   * Interrompt la réponse en cours. `true` : le harnais l’arrête, puis l’annonce par un état « idle », après quoi la
   * session prend un autre message ; `false` : rien ne tournait, aucun état ne suivra.
   */
  cancel(tasks?: TaskFate): Promise<boolean>;
  close(tasks?: TaskFate): Promise<void>;
}

export interface SessionOptions {
  provider: Provider;
  /** Dossier de travail de la conversation. */
  cwd: string;
  /** Dossier de l’espace : l’agent y écrit librement même s’il travaille ailleurs. */
  spaceDir?: string;
  /** Conversation à laquelle rattacher les outils d’Alfred. */
  conversation?: string;
  model?: string;
  effort?: string;
  /** Consignes d’Alfred, hors du fil des messages. */
  instructions?: string;
  /** Historique rejoué dans une session neuve, à part des consignes : à la reprise, celles-ci restent identiques. */
  history?: string;
  resumeSessionId?: string;
  autonomy: Autonomy;
  title?: string;
  onEvent: (event: HarnessEvent) => void;
}

export interface HarnessModel {
  id: string;
  /** Nom avec sa version, tel que le harnais le donne (« Opus 5.6 ») ; sans version connue, le nom seul (« Opus »). */
  name: string;
  efforts: string[];
  /** Alias (`opus`) : il suit la dernière version ; `name` dit celle qu’il lance aujourd’hui. */
  alias?: boolean;
  /** Modèle exact que lance cet identifiant, d’après le harnais. */
  resolved?: string;
  /** Ancienne version : nommée si elle sert, pas proposée. */
  older?: boolean;
}

/**
 * Modèle que le harnais a déclaré avoir lancé (`model`) pour un choix (`asked`, absent : son modèle par défaut). Il ne
 * vaut que pour ce choix : après un changement de modèle, la version lancée est à nouveau inconnue.
 */
export interface LaunchedModel {
  provider: Provider;
  asked?: string;
  model: string;
}

/**
 * Consigne de OneApp pour Codex : des lectures simples et séparées portent les métadonnées read, search et listFiles
 * (affichées « Lu », « Recherché »), et `apply_patch` celles des fichiers modifiés.
 */
export const CODEX_FILE_TOOLS =
  "Pour lire des fichiers, faites des appels de lecture simples et distincts (par exemple cat ou sed selon le shell disponible). Séparez les lectures des recherches, listes de dossiers, commandes Git et tests : ne les réunissez pas dans un même appel avec &&, ; ou un script. Cela permet à Codex de fournir les métadonnées read, search et listFiles à Alfred. Vous pouvez effectuer plusieurs appels de lecture indépendants en parallèle. Pour modifier des fichiers texte existants ou en créer, privilégiez l’outil natif apply_patch lorsqu’il est disponible. Réservez les commandes shell aux lectures, recherches, tests et opérations qui nécessitent réellement le shell. Évitez de réécrire un fichier texte avec cat, echo ou un script lorsque apply_patch convient : ses événements permettent à Alfred d’afficher précisément les fichiers modifiés.";

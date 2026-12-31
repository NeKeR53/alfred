import type { StoreApi } from "zustand";
import type { Autonomy, Provider, TaskFate, TaskOutput } from "./harness";
import type { CardSettings, Conversation, ConversationHeader, ConversationRuntime, UserMessage } from "./model";
import type { TitlingModel } from "./titling";

export interface AgentDefaults {
  provider: Provider;
  autonomy: Autonomy;
  /** Modèle et effort retenus pour chaque harnais. */
  models: Partial<Record<Provider, { model?: string; effort?: string }>>;
}

export interface NewConversation {
  /** Identifiant choisi d’avance : la fenêtre Agent détachée crée la conversation chez elle et dans la principale. */
  id?: string;
  provider?: Provider;
  model?: string;
  effort?: string;
  cwd?: string;
  autonomy?: Autonomy;
  title?: string;
  origin?: Conversation["origin"];
  /** Module avec lequel l’utilisateur travaille (`Conversation.module`). */
  module?: string;
  /** Agent d’Alfred qui tient la conversation (`Conversation.agent`) ; absent ou `alfred` : Alfred. */
  agent?: string;
  /** Fil de son agent (AP-15, `thread.ts`). */
  thread?: boolean;
  /** Réglages de la fiche que ce fil vient de recevoir (AP-135). */
  card?: CardSettings | undefined;
}

export interface SendOptions {
  /**
   * Pendant une réponse : `now` envoie tout de suite (glissé dans la réponse en cours si l’agent le permet, sinon
   * après l’avoir interrompue) ; sans `now`, le message rejoint la file.
   */
  now?: boolean;
  /**
   * Avec `now` : la réponse en cours n’est jamais interrompue. Si l’agent ne sait pas y glisser le message, il attend
   * dans la file et part à la fin de la réponse (précision d’une coordinatrice à son délégué).
   */
  keepReply?: boolean;
  /** Identifiant du message : un message déjà dans le fil ou dans la file sous cet identifiant est ignoré. */
  messageId?: string;
}

/** Point de départ de « Repartir d’ici » : le message de l’utilisateur du tour, ou la réponse qui le termine. */
export type ForkPoint = "user" | "reply";

/** Le magasin des conversations, reçu en paramètre par ce qu’il lance. */
export type AgentStore = StoreApi<AgentState>;

export interface AgentState {
  headers: ConversationHeader[];
  loaded: Record<string, Conversation>;
  runtime: Record<string, ConversationRuntime>;
  activeId: string | null;
  defaults: AgentDefaults;
  /**
   * Modèle qui nomme les conversations d’après leur premier message (réglage `agents.titling`, Réglages › Agent) ;
   * absent, le modèle par défaut.
   */
  titling?: TitlingModel | null;
  ready: boolean;
  /** Chargement impossible : rien n’est enregistré tant qu’un nouvel essai (`retryLoad`) n’a pas réussi. */
  loadError?: string;
  /** Enregistrement impossible ; effacé au premier enregistrement réussi. */
  saveError?: string;
  /**
   * Demandes de recoller le relevé en bas, par conversation : le compteur augmente à chaque envoi de l’utilisateur,
   * le relevé le suit même si l’utilisateur était remonté, comme dans OneApp.
   */
  follow: Record<string, number>;
  load: () => Promise<void>;
  /** Nouvel essai après un chargement impossible. */
  retryLoad: () => Promise<void>;
  /** Nouvel essai des enregistrements en échec ; l’échec reste dans `saveError`. */
  retrySave: () => Promise<void>;
  /** Enregistre tout de suite ce qui attend de l’être ; rejette si un enregistrement échoue (fermeture de la fenêtre). */
  flush: () => Promise<void>;
  /** Écrit cette conversation tout de suite ; faux si le cœur refuse, ou si l’historique n’est pas lu. */
  persist: (id: string) => Promise<boolean>;
  setDefaults: (defaults: AgentDefaults) => Promise<void>;
  open: (id: string | null) => Promise<void>;
  /** Affiche une conversation sur la page Agent depuis l’extérieur : notification, lien, palette de commandes. */
  show: (id: string) => Promise<void>;
  /** Charge une conversation sans en faire la conversation ouverte de la page Agent. */
  ensureLoaded: (id: string) => Promise<void>;
  create: (options?: NewConversation) => Conversation;
  update: (id: string, patch: Partial<ConversationHeader>) => void;
  /** Nouveau titre ; vide, l’ancien est gardé. */
  rename: (id: string, title: string) => Promise<void>;
  /** Masque la conversation de la liste sans rien effacer ; une réponse en cours est arrêtée. */
  archive: (id: string) => Promise<void>;
  unarchive: (id: string) => Promise<void>;
  markUnread: (id: string) => Promise<void>;
  /**
   * Envoie un message, comme dans OneApp. Un message vide est refusé (« Saisissez un message. ») ; seulement des pièces
   * jointes, il part avec « Analyse les fichiers joints. ». Pendant une réponse, il rejoint la file (50 messages au
   * plus) ou part tout de suite avec `now`.
   */
  send: (id: string, message: UserMessage, options?: SendOptions) => Promise<void>;
  /**
   * Garde dans le fil un échange fait sans l’agent : les mots `text`, et ce qui a eu lieu (`done`). Aucun modèle n’est
   * appelé ; l’agent l’apprend avec le message suivant. Le même `messageId` ne s’inscrit qu’une fois.
   */
  record: (id: string, messageId: string, text: string, done: string) => Promise<void>;
  /** Relance le dernier message après une erreur ou une interruption, comme « Relancer l’exécution » dans OneApp. */
  retry: (id: string) => Promise<void>;
  /** Donne au fil de `agent` les réglages de sa fiche, si elle a changé (AP-135). */
  followCard: (agent: string) => Promise<void>;
  /**
   * Renvoie tel quel le message de l’utilisateur du tour `turnId`, pièces jointes et références comprises, à la suite
   * du fil (« Relancer le message ») ; pendant une réponse, il rejoint la file.
   */
  resend: (id: string, turnId: string) => Promise<void>;
  /**
   * « Repartir d’ici » : nouvelle conversation « {titre} · reprise » qui reprend le fil jusqu’au tour `turnId`, sans
   * lui depuis son message (`from: "user"`), avec lui depuis sa réponse (`from: "reply"`, par défaut). Elle est ouverte ; sa
   * première session reçoit cet historique. Rend son identifiant et, depuis un message, ce message à remettre dans la
   * saisie.
   */
  fork: (id: string, turnId: string, from?: ForkPoint) => Promise<{ id: string; draft?: UserMessage }>;
  /** Applique l’ordre choisi (glisser-déposer) à la file ; une liste qui ne reprend pas toute la file est ignorée. */
  reorderQueued: (id: string, queuedIds: readonly string[]) => void;
  /** Avance (-1) ou recule (+1) un message d’un rang dans la file (flèches sur la poignée). */
  moveQueued: (id: string, queuedId: string, offset: -1 | 1) => void;
  /** Envoie tout de suite un message de la file, comme « Envoyer maintenant » dans OneApp. */
  sendQueuedNow: (id: string, queuedId: string, options?: Pick<SendOptions, "keepReply">) => Promise<void>;
  /** Retire un message de la file et le rend, pour le remettre dans la saisie. */
  unqueue: (id: string, queuedId: string) => UserMessage | undefined;
  /** Change le texte d’un message de la file, modifié en place dans le relevé ; vide, il est refusé. */
  editQueued: (id: string, queuedId: string, text: string) => void;
  /**
   * Coupe la réponse en cours, et elle seule. Le bouton « Arrêter » appelle `stop`. `tasks` : le sort des commandes de
   * fond ; `drop` sans précision.
   */
  cancel: (id: string, options?: { tasks?: TaskFate }) => Promise<void>;
  /**
   * « Arrêter » de l’utilisateur (AP-80) : la réponse, la voix, et tout ce que l’agent a confié pour elle. Rejette si
   * une partie n’a pas pu s’arrêter ; la réponse, elle, est déjà coupée.
   */
  stop: (id: string) => Promise<void>;
  /** Arrête une seule tâche de l’agent (commande de fond, sous-agent) ; rejette si le harnais ne sait pas le faire. */
  stopTask: (id: string, taskId: string) => Promise<void>;
  /** Ajoute aux tâches de la conversation les travaux de sous-agent gardés sur le disque (AP-142). */
  loadTasks: (id: string) => Promise<void>;
  /** Fin de la sortie d’une commande de fond, tant que la session de la conversation est ouverte. */
  taskOutput: (id: string, taskId: string, known?: number) => Promise<TaskOutput>;
  answerApproval: (id: string, approvalId: string, optionId: string) => Promise<void>;
  remove: (id: string) => Promise<void>;
  undoTurn: (id: string, turnId: string) => Promise<void>;
  /** Annule une suite de tours enchaînés : leurs commits sont défaits du plus récent au plus ancien. */
  undoTurns: (id: string, turnIds: readonly string[]) => Promise<void>;
}

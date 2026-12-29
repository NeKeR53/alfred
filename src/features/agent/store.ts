/**
 * Conversations d’agents : liste, relevé de chaque tour et session vivante dans le harnais. Les sessions restent
 * ouvertes d’un message à l’autre ; changer de harnais, de modèle ou d’autonomie en rouvre une au message suivant.
 * Une session au repos depuis 10 min est fermée pour libérer son CLI ; une session qui ne peut pas être reprise est
 * remplacée par une session neuve qui reçoit l’historique à côté de ses consignes.
 */
import { create } from "zustand";
import { ALFRED_LOCALES, alfredMessages, messages } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import type { FileLines } from "../../lib/types";
import { notify } from "../../shell/notifications";
import { isSecondaryWindow } from "../../shell/pageWindowMode";
import { recordMonitorEvent } from "../../shell/performance/performanceMonitor";
import { isCreator, useShell } from "../../shell/store";
import { bindMainWindowClose } from "../../shell/windowClose";
import {
  ALFRED_AGENT,
  BUILDER_AGENT,
  knownAgents,
  type RosterAgent,
  rosterStore,
  workingAgents,
} from "../roster/store";
import { tracesStore } from "../roster/traces";
import { hush, speakReply } from "../voice/api";
import { isSpokenRequest } from "../voice/spokenRequest";
import { currentLabel, isAgentConversation } from "./agentLabel";
import { appliedAutonomy } from "./autonomy";
import { backgroundNews, backgroundWorkOf, isAutomationRun, splitContract, threadShowing } from "./backgroundWork";
import { followedCard } from "./cardSettings";
import {
  type AgentTask,
  type ApprovalRequest,
  type Autonomy,
  CODEX_FILE_TOOLS,
  createSession,
  type HarnessEvent,
  type HarnessSession,
  noteLaunched,
  PROVIDER_LABEL,
  type Provider,
  type TaskFate,
  type TaskOutput,
  usableProvider,
} from "./harness";
import { MINUTE_MS, nextMinute } from "./minute";
import {
  type AgentQuestion,
  AUTOMATION_TURN,
  aboutTurn,
  boundedActivityContent,
  type CardSettings,
  type Conversation,
  type ConversationHeader,
  type ConversationRuntime,
  cleanConversationTitle,
  compactForStorage,
  conversationTitle,
  finalQuestion,
  hasRunningWork,
  INSTRUCTIONS_SCOPE,
  InvalidConversationError,
  isFollowUp,
  LATERAL_TURN,
  lastAssistantText,
  MAX_INSTRUCTIONS_BYTES,
  MAX_QUEUED_MESSAGES,
  markedText,
  noticeItem,
  outgoingText,
  PILL_TURN,
  plainText,
  preparedMessage,
  QUESTION_INSTRUCTIONS,
  type QueuedMessage,
  replayedHistory,
  requestTurn,
  type Turn,
  type TurnItem,
  type UserMessage,
  utf8Length,
  validateConversation,
  validateHeaders,
  WATCH_TURN,
  WORKER_TURN,
} from "./model";
import { listedConversations } from "./pageOrigin";
import { useAgentPreferences } from "./panel/agentPreferences";
import { finishedPart, sameDisplay } from "./streamText";
import { notifySystem } from "./systemNotification";
import { addToCourse, type CourseItem } from "./taskCourse";
import {
  freshSessionText,
  lastExchange,
  recentHistory,
  type SessionBrief,
  type SessionReason,
  sessionDigest,
  sessionHoursOf,
  sessionRotation,
  sessionTurns,
  THREAD_INSTRUCTIONS,
  threadOf,
} from "./thread";
import { needsAutoTitle, type TitlingModel, watchConversationTitles } from "./titling";
import { createSilenceWatch, type WatchedTurn } from "./watchdog";

export interface AgentDefaults {
  provider: Provider;
  autonomy: Autonomy;
  /** Modèle et effort retenus pour chaque harnais. */
  models: Partial<Record<Provider, { model?: string; effort?: string }>>;
}

const DEFAULTS: AgentDefaults = { provider: "claude", autonomy: "ask", models: {} };
const idleRuntime: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };

/** Tâches gardées par conversation : au-delà, les plus anciennes tâches finies sont oubliées. */
export const MAX_KEPT_TASKS = 500;

/** Tâches de la session, bornées : toutes celles en cours, puis les plus récentes des finies. */
function keepTasks(tasks: Record<string, AgentTask>): Record<string, AgentTask> {
  const all = Object.values(tasks);
  if (all.length <= MAX_KEPT_TASKS) return tasks;
  const finished = all.filter((task) => task.status !== "running").sort((a, b) => (b.endedAt ?? 0) - (a.endedAt ?? 0));
  const kept = [...all.filter((task) => task.status === "running"), ...finished].slice(0, MAX_KEPT_TASKS);
  return Object.fromEntries(kept.map((task) => [task.taskId, task]));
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

interface AgentState {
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
  answerQuestion: (id: string, requestId: string, result: unknown, error?: string) => Promise<void>;
  remove: (id: string) => Promise<void>;
  undoTurn: (id: string, turnId: string) => Promise<void>;
  /** Annule une suite de tours enchaînés : leurs commits sont défaits du plus récent au plus ancien. */
  undoTurns: (id: string, turnIds: readonly string[]) => Promise<void>;
}

type Live = { session: HarnessSession; signature: string };
const sessions = new Map<string, Live>();
/** Session neuve décidée au début d’un tour du fil (AP-15), lue par l’ouverture de la session. */
const rotations = new Map<string, { reason: SessionReason; topic?: string }>();

/** Péremption des sessions du fil (Réglages › Agent) ; 6 h tant que les préférences ne sont pas lues. */
function sessionHours(): number {
  return sessionHoursOf(useAgentPreferences.getState().values.sessionHours);
}

/**
 * Résumés et mémoire pour une session neuve du fil ; en panne, la session part sans. Le cœur borne la recherche dans
 * la mémoire (3 s, `agent_sessions.rs`) : une recherche lente ne retient pas le message.
 */
function threadBrief(conversation: string, request: string): Promise<SessionBrief | undefined> {
  return invoke<SessionBrief | null>("roster.session.brief", { conversation, request }).then(
    (value) => {
      if (value?.errors?.length) console.warn("Reprise de session incomplète :", value.errors.join(" ; "));
      return value ?? undefined;
    },
    (error: unknown) => {
      console.warn("Reprise de session sans résumés ni mémoire :", error);
      return undefined;
    },
  );
}
/**
 * Génération de la session vivante de chaque conversation. Fermer une session pour en ouvrir une autre (modèle ou
 * autonomie changés) ne doit pas terminer le tour en cours : ses derniers événements sont ignorés.
 */
const generations = new Map<string, number>();
const nextGeneration = (id: string) => {
  const generation = (generations.get(id) ?? 0) + 1;
  generations.set(id, generation);
  return generation;
};
/** Attentes de fin de tour, pour les pages qui lancent un agent et en attendent la réponse. */
const turnWaiters = new Map<string, Array<(turn: Turn) => void>>();
const saveTimers = new Map<string, ReturnType<typeof setTimeout>>();
/** Échanges déjà rangés en archive (AP-122), encore montrés dans un fil que l’utilisateur regarde. */
const movedTurns = new Map<string, Set<string>>();

/** Ce qui part dans les archives d’un fil (`conversations.tidy`). */
interface ArchivedPart {
  id: string;
  turns: string[];
  archivedUntil: number;
  archives: unknown[];
}

/** Fenêtres secondaires qui recopient les conversations : elles peuvent montrer un fil que celle-ci ne montre pas. */
let mirrors = 0;
export function noteMirrors(count: number) {
  mirrors = count;
}

/** Rien à faire dans la première minute, puis une fois par heure. */
const TIDY_EVERY_MS = 60 * 60_000;
let nextTidy = 0;

function withoutMoved(conversation: Conversation): Conversation {
  const moved = movedTurns.get(conversation.id);
  if (!moved) return conversation;
  return { ...conversation, turns: conversation.turns.filter((turn) => !moved.has(turn.id)) };
}
/** Conversations dont le dernier enregistrement a échoué : retentées par `retrySave` et à la fermeture. */
const failedSaves = new Set<string>();
/**
 * Tours partis sans photo de départ (budget dépassé, photos trop lentes) : leur photo de fin est prise quand même, pour
 * servir de départ au tour suivant. Photos et budget vivent dans le cœur (`turn_photos.rs`, comme T3 Code).
 */
const photoless = new Set<string>();
/**
 * Réponses interrompues dont la session est gardée, tant que le harnais n’a pas confirmé l’arrêt : ses derniers
 * événements sont ignorés. La fonction rend le verdict : confirmé (`true`), ou session à fermer.
 */
const interrupts = new Map<string, (confirmed: boolean) => void>();
/** Dernier signe du CLI pour le tour en cours de chaque conversation, pour la surveillance du silence. */
const lastEventAt = new Map<string, number>();
/**
 * Sessions ouvertes en reprenant une session du harnais, tant que la reprise n’est pas confirmée par un premier
 * événement. Une reprise refusée (session introuvable dans le CLI) est rattrapée par une session neuve ; les erreurs
 * reçues d’ici là sont retenues.
 */
const resuming = new Map<string, { errors: string[] }>();
/** Notifications déjà montrées, une par tour et par sorte, comme dans OneApp. */
const announced = new Set<string>();
/** Ce que la pastille a déjà dit d’un tour, et sa carte dans la pile (AP-130). */
interface InPill {
  told: boolean;
  card?: string | undefined;
  /** La suite d’une question répondue (AP-182) : finie, elle ne laisse aucune ligne dans la cloche. */
  settled?: boolean;
}
const UNTOLD: InPill = { told: false };
/**
 * Tour de chaque élément reçu depuis le dernier envoi, comme `itemTurnIds` de OneApp : après une orientation, la
 * suite d’une activité commencée avant elle reste dans son tour au lieu d’apparaître en double dans le suivant.
 */
const itemTurns = new Map<string, Map<string, string>>();
/** Conversations dont un message est en train d’être glissé dans la réponse : la surveillance du silence attend. */
const steering = new Set<string>();
/**
 * Accusés reçus pour un message qui n’est pas encore un tour : celui qu’on glisse dans la réponse en cours. Le
 * harnais peut accuser réception avant de rendre la main ; le tour créé ensuite reprend cet état.
 */
const earlyDeliveries = new Map<string, "received" | "processing">();
/** Réponse finie pendant qu’un message s’y glissait : sa fin attend de savoir à qui elle revient. */
const heldIdle = new Set<string>();
/**
 * Message glissé que l’agent n’a peut-être pas pris avant de finir (son tour, par conversation) : le harnais l’ouvre
 * alors lui-même, et cette première fin n’est pas la sienne.
 */
const awaited = new Map<string, string>();
/** Cette première fin, mise de côté (son tour, par conversation) : sans suite du harnais, c’est la bonne. */
const heldEnds = new Map<string, string>();
/**
 * Tour fini faute de suite (par conversation) : une suite tardive le rouvre. Gardé jusqu’au tour suivant ; le temps que
 * Claude Code accuse réception de celui-ci, ce qui arrive est encore à lui (`fed` : il en est arrivé).
 */
const unended = new Map<string, { turnId: string; snapshot: Turn["snapshot"]; fed?: boolean }>();
/** Tours rouverts, ou complétés après coup : leur vraie fin se dit, la première n’ayant rien dit. */
const revived = new Set<string>();
const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
/** Tours partis alors qu’une suite pouvait encore arriver : leur fin peut être celle d’avant, ils restent à rouvrir. */
const doubtful = new Set<string>();
/** Événements qui écrivent une réponse : ils rouvrent un tour fini faute de suite. */
const ANSWERING = new Set<HarnessEvent["type"]>(["message", "activity", "activityDelta", "approval"]);
/** Événements qui prouvent qu’une suite s’écrit : la fin mise de côté n’est plus celle du tour. */
const RESUMED = new Set<HarnessEvent["type"]>([
  "message",
  "activity",
  "activityDelta",
  "approval",
  "plan",
  "delivery",
  "error",
]);
/** Événements où un message qui attend peut partir : une étape du harnais, un accord réglé, un accusé. */
const DELIVERY_STEPS = new Set<HarnessEvent["type"]>(["status", "activity", "approvalClosed", "delivery"]);
/** Refus qui disent que le harnais n’a rien reçu. Tout autre échec laisse le doute : l’accusé tranche. */
const NOT_RECEIVED =
  /ne prépare plus de réponse|est fermée|prépare déjà une réponse|not ?steerable|no active turn|expected (active )?turn/i;

/** Durée de repos après laquelle la session CLI d’une conversation est fermée pour libérer son processus. */
export const IDLE_SESSION_MS = 10 * 60_000;
/** Après la fin d’un sous-agent natif, le temps où une réponse du harnais est la sienne (AP-87). */
const WORKER_WAKE_MS = 2 * 60_000;
/** Commandes de fond arrêtées par l’utilisateur, par `conversation:tâche` (AP-151). */
const userStopped = new Set<string>();
/** Le tour pendant lequel le travail d’un tour `worker-` a été lancé : sa suite en descend (AP-182). */
const launchedIn = new Map<string, string>();
/** Annonces regroupées pendant une réponse : au plus une mise à jour toutes les 120 ms (8 rendus par seconde). */
const STREAM_INTERVAL_MS = 120;
const SELECTED_KEY = "alfred.agents.selected";
const loadError = () => messages().agent.store.loadError;

/** Titre d’une conversation neuve, dans la langue en cours ; celui des autres langues reste reconnu. */
export const newConversationTitle = () => messages().agent.newConversation;
const isNewConversationTitle = (title: string) =>
  ALFRED_LOCALES.some((locale) => alfredMessages(locale.id).agent.newConversation === title);

/** États d’une activité close : une autre reste ouverte jusqu’à la fin du tour. */
const SETTLED_ACTIVITY = new Set<string>(["completed", "failed", "cancelled", "stopped"]);

const newId = (): string => crypto.randomUUID();
const message = (error: unknown) => errorMessage(error);

/** Mode réellement appliqué (AP-100), d’après la fiche de l’agent lue par la coquille. */
const modeOf = (conversation: Conversation) =>
  appliedAutonomy(conversation, knownAgents(rosterStore.useStore.getState().data));

/**
 * Changements de la fiche de chaque agent qui règlent son harnais (dossiers, skills, outils) : la session ouverte ne les
 * a pas ; elle reprend avec eux au message suivant.
 */
const cardChanges = new Map<string, number>();

/** Borne de l’attente de la liste des agents avant un envoi : elle ne retient pas le message. */
const CARD_WAIT_MS = 2_000;

/** Fiche lue de l’agent d’un fil ; Alfred et Builder n’en ont pas de modifiable. */
function cardOfThread(conversation: ConversationHeader) {
  if (!conversation.thread) return undefined;
  const agents = rosterStore.useStore.getState().data?.agents;
  return agents?.find((card) => card.id === conversation.agent && !card.builtIn && !card.error);
}

/** Harnais et modèle demandés à l’ouverture d’une session. */
type Asked = Pick<Conversation, "provider" | "model">;

function signature(conversation: Conversation) {
  return [
    conversation.provider,
    conversation.model,
    conversation.effort,
    modeOf(conversation),
    conversation.cwd,
    conversation.module ?? "",
    cardChanges.get(conversation.agent ?? ALFRED_AGENT) ?? 0,
  ].join("|");
}

/** Commande `alfred plan …` (même derrière `sh -lc`, `powershell -Command`, un chemin complet) ou outil `alfred_plan`. */
export function isPlanCall(title: string, detail: string | undefined) {
  if (["alfred_plan", "mcp__alfred__plan"].includes(title.trim())) return true;
  return (
    detail !== undefined &&
    !/[;|`]|&&|\$\(/.test(detail.split(/alfred(?:\.exe|\.cmd)?\s+plan\b/i)[0] ?? "") &&
    /(?:^|[\s'"&/\\])alfred(?:\.exe|\.cmd)?\s+plan(?:\s|$|['"])/i.test(detail)
  );
}

/**
 * Socle des consignes de Builder, hors du fil : qui il est, où est l’espace, les contraintes non négociables,
 * la façon de parler, la preuve avant « c’est fait », et la méthode. Le détail a une seule source : AGENTS.md (chargé
 * d’office par le harnais), avec l’index « besoin → fichier » où l’agent pioche, et la marche à suivre de chaque
 * intention (`alfred guide <intention>`, docs/espace/marches/).
 */
function instructions(spaceDir: string, cwd: string) {
  return [
    // Builder (profil créateur, AP-6) construit avec le SDK au premier plan.
    "Tu es Builder, l’agent d’Alfred qui construit pages, panneaux et fonctions dans l’espace de travail de l’utilisateur, avec le SDK (`@alfred/sdk`).",
    `Son espace de travail est le dossier ${spaceDir} : pages, panneaux, fonctions et clients y sont rangés par module.`,
    guideLine(spaceDir, cwd),
    "Méthode : lance `alfred guide <intention>` (section 2 du guide ; sans page, pas de module : page, fonction, service, table, autre-module, corriger, deboguer…) et suis ses étapes. Avant d’employer un composant, sa fiche : `alfred guide <Composant>`. S’il te manque une règle, prends le fichier du besoin dans l’index du guide (section 2). Chaque sortie d’`alfred` dit l’étape suivante (`next`) : suis-la.",
    "Non négociable : la section 3 du guide de l’espace (imports permis, aucun style propre, services par leur connecteur, aucun secret dans l’espace, pas de `git`, rien hors de ta tâche, interface en français).",
    "Avant d’agir, un court message : ce que tu as compris, tes grandes étapes, ce que tu supposes. Puis ton plan (outil de liste de tâches de ton harnais, sinon `alfred plan`). Une question seulement si tu es bloqué. À la fin, un compte rendu point par point. Vouvoie l’utilisateur, sans jargon.",
    "Pas de « c’est fait » sans preuve : `alfred verify <module/page>` (check, capture, console) par page touchée et finie ; `alfred check --module <module>` sans page ; cite sa phrase `report`. Code inchangé : ne relance pas. Sans capture possible, dis-le ; jamais « vérifié » sans preuve ; ni navigateur, ni chrome-ai, ni dev-browser, ni skill de test, malgré tes réglages personnels.",
    "Réponds en français.",
  ].join("\n");
}

/** Le guide de l’espace : chargé d’office par le harnais, ou à lire une fois. */
function guideLine(spaceDir: string, cwd: string) {
  // Le séparateur du dossier est repris : un chemin Windows reste en barres inverses.
  const separator = spaceDir.includes("\\") ? "\\" : "/";
  const guide = `${spaceDir}${separator}AGENTS.md`;
  // Chaque harnais charge d’office l’AGENTS.md (ou le CLAUDE.md) de son dossier de travail et de ses parents : le
  // faire relire coûtait une lecture à chaque message, car ces consignes accompagnent chaque tour.
  return cwd === spaceDir || cwd.startsWith(spaceDir + separator)
    ? `Ton harnais a déjà chargé le guide de l’espace (${guide}) dans ton contexte : règles, marches à suivre, index « besoin → fichier ».`
    : `Lis ${guide} une seule fois dans cette conversation : règles, marches à suivre et index « besoin → fichier ».`;
}

/** Fil où l’utilisateur parle à Alfred : ni page, ni module, ni passage d’automatisation, ni tâche confiée. */
const delegates = (conversation: Conversation) =>
  (conversation.agent ?? ALFRED_AGENT) === ALFRED_AGENT &&
  !conversation.origin &&
  !conversation.module &&
  !isDelegate(conversation);

/**
 * Consignes d’Alfred (AP-35) : il répond, lit, prépare et confie, pour rester disponible. Construire est le métier de
 * Builder, par consigne seulement : aucun refus d’Alfred (2026-12-22, `docs/garde-fous.md`). `creator` : Builder travaille ici ;
 * `delegate` : cette conversation mène une tâche confiée. `front` : un fil où l’utilisateur parle à Alfred (`delegates`),
 * où il confie avant d’enquêter (AP-138) ; pages, modules et passages gardent les consignes d’avant.
 */
function alfredInstructions(
  spaceDir: string,
  cwd: string,
  { creator, delegate, front }: { creator: boolean; delegate: boolean; front: boolean },
) {
  return [
    delegate
      ? "Tu es Alfred. Tu mènes ici une tâche confiée."
      : front
        ? "Tu es Alfred. Ta mission principale est de diriger, pour rester disponible."
        : "Tu es Alfred. Ta mission principale est de diriger, pour rester disponible : un travail va d’abord à l’agent de son métier ; sinon, tu le fais s’il est court, ou tu le confies à un worker.",
    `Son espace de travail : ${spaceDir} (pages, panneaux, fonctions et clients, par module).`,
    guideLine(spaceDir, cwd),
    `Construire n’est pas ton métier, c’est celui de Builder : toute page, panneau, module, fonction, table ou connecteur, même une retouche${front ? " ou un défaut" : ". Cela passe avant le guide"}. Un agent sans page : skill et script gardé${front ? "" : " (section 2)"}.`,
    delegate
      ? "Tu mènes une tâche confiée : si elle demande de construire, rends `needs_information` et dis-le."
      : creator && front
        ? "Construction ou défaut : d’abord `alfred send_to_agent --agent builder`, avec les mots de l’utilisateur et ce que tu sais. Ni enquête (journal, base), ni question avant : Builder enquête. Son `needs_information` : pose la question (`alfred ask_user` ; maquette : un élément `show.image`, son chemin, sans `action`), puis `alfred relaunch_task`."
        : creator
          ? 'Une demande de construction : s’il manque une information qui change le résultat, demande-la d’abord ; sinon confie-la aussitôt (`alfred send_to_agent --agent builder "mission complète"`, avec la page ou le module). Une maquette rendue par `needs_information` : fais-la valider (`alfred ask_user`, un élément `show.image` : son chemin, sans `action`), puis `alfred relaunch_task` avec la réponse. Suivi : `alfred task_status`.'
          : "Une demande de construction demande le profil créateur, que l’utilisateur choisit dans les Réglages : dis-le-lui en une phrase.",
    ...(delegate
      ? []
      : [
          front
            ? "Ne renvoie jamais l’utilisateur vers un agent : confie toi-même. Ta mission vaut sa demande."
            : "Ne renvoie jamais l’utilisateur vers un agent : confie (`alfred send_to_agent`, ou `alfred relaunch_task` avec ce qui manque), puis rends compte. Ta mission vaut sa demande.",
        ]),
    'Réunion à écouter ou transcrire : lance aussitôt `alfred meeting_start --title "Réunion"`, sans guide ni question ; jamais sans demande. Dis juste sa sortie et termine ton tour. Puis `alfred meeting_stop`, `_read`, `_show`, `_name`.',
    delegate
      ? "`alfred guide <intention>` (lire, script, capacites) donne les étapes et les commandes. Erreur `module-model` (module secret) : `alfred delegate`, une tâche avec `module`, puis `alfred task_status --wait 90`. Regarder une page : `alfred page_screenshot <module/page>`. Suis le `next` de chaque sortie d’`alfred`."
      : front
        ? "`alfred guide <intention>` (reglages, theme, vue…) donne les commandes. Voir une page : `alfred page_screenshot <module/page>`. Suis chaque `next`."
        : "Te reviennent : réglages, agents, automatisations, réunions, mémoire. `alfred guide <intention>` (reglages, script, automatiser, capacites, theme, vue) donne tout. Regarder une page : `alfred page_screenshot <module/page>`. Suis le `next` de chaque sortie.",
    "Non négociable : ni secret ni `git` dans l’espace ; ne modifie ni AGENTS.md, CLAUDE.md, docs/alfred/, .alfred/, alfred.json, ni rien hors de ta tâche.",
    `${front ? "Plan pour ton propre travail seulement, jamais pour confier" : "Plusieurs étapes : pose ton plan"} (liste de tâches de ton harnais, sinon \`alfred plan\`), 30 caractères au plus par étape. Vouvoie l’utilisateur, sans jargon.`,
    "Réponds en français, court, le résultat d’abord : ni préambule, ni récapitulatif, ni politesse finale. Un contenu demandé reste entier.",
  ].join("\n");
}

/** Conversation qui mène une tâche confiée par une autre : elle rend un rapport, l’utilisateur ne la lit pas. */
const isDelegate = (conversation: { parent?: string }) => Boolean(conversation.parent);

/**
 * Règle de délégation d’Alfred (AP-8, AP-43, AP-45, AP-82, AP-138) : il trie d’abord ; l’agent du domaine fait le travail,
 * même court ; sans agent, Alfred fait en direct ce qui tient en une ou deux commandes, un worker le reste, puis Alfred
 * propose un agent. C’est une consigne : le cœur ne refuse rien
 * et ne compte rien (2026-12-22). Chaque agent y est avec sa mission et ce que
 * ses skills savent faire (AP-85), sinon Alfred ne sait pas lequel couvre la demande. Builder a déjà sa ligne
 * (`alfredInstructions`).
 */
function delegationLines(front: boolean): string {
  // `knownAgents` : tant que la liste n’est pas lue, les agents intégrés comptent déjà.
  const others = workingAgents(
    knownAgents(rosterStore.useStore.getState().data),
    isCreator(useShell.getState()),
  ).filter((agent) => agent.id !== ALFRED_AGENT && agent.id !== BUILDER_AGENT);
  const offer =
    "Si le domaine peut revenir (mails, tickets…), propose avec son résultat l’agent qui s’en chargerait ; s’il dit oui : `alfred propose_agent`, tous réglages donnés, actif aussitôt.";
  const worker = front
    ? `un worker (sous-agent de ton harnais, en arrière-plan) : enquête, recherche, script, automatisation, agent à créer, réglage à étapes. Un par partie indépendante. Il ne parle pas à l’utilisateur (ni \`ask_user\`, ni \`say\`) : il te rend ses questions, tu les poses. Son résultat te revient. ${offer}`
    : `lance un worker : un sous-agent de ton harnais, en arrière-plan, avec la mission complète ; un par partie indépendante. Il a tes accès ; son résultat te revient ici. ${offer}`;
  const small =
    "fais-la toi-même si elle est courte (quelques commandes, `alfred api` puis `alfred run`), sans la découper.";
  const rest = front ? `Tout le reste va à ${worker}` : `${small} Sinon, ${worker}`;
  const team = others.length
    ? [
        `Un de ces agents couvre la demande, même en partie : ${front ? "tout de suite, sans rien lire, " : ""}\`alfred send_to_agent --agent <id> "mission complète"\`, même si elle est courte.`,
        ...others.map((agent) => {
          const skills = agent.covers ?? agent.skills;
          const can = skills.length ? ` Skills : ${skills.join(" ; ")}.` : "";
          return `- ${agent.name} (\`${agent.id}\`) : ${agent.mission}${can}`;
        }),
        'Choisis par ce que l’agent sait faire (mission OU skills), pas par son nom. Ses skills couvrent la demande mais son nom ou sa mission sont trop étroits (« Mails », dont le skill lit aussi l’agenda) : `alfred widen_agent --id <id> --name "Outlook" --mission "…"`, puis confie-la-lui, et dis ce changement en une phrase ; `--undo` l’annule. Jamais un second agent pour les mêmes skills.',
        `Un skill donné à un agent est à lui : ne lance ni ses commandes, ni ses scripts, et ne le confie pas à un sous-agent.${front ? "" : " « Lis mes 10 derniers mails » part à l’agent des mails, sans rien lire avant."}`,
        front ? rest : `Aucun ne la couvre : ${rest}`,
      ]
    : [`Aucun agent de métier n’existe encore${front ? ". " : " : "}${rest}`];
  return [
    ...(front
      ? [
          "Trie d’abord, avant toute lecture ou commande : en direct ou confié. En direct si la réponse est connue ou tient en une ou deux commandes rapides (15 s) : répondre, montrer, réglage, souvenir, état d’une tâche, écoute, question. Après deux commandes, confie la suite avec tes trouvailles.",
        ]
      : []),
    ...team,
    // Leur mode d’emploi est dans l’aide de chaque outil : ce guide part à chaque session.
    "Fiches : `alfred propose_agent`, `remove_agent`, `attach_module`.",
    ...(front ? [] : ["Un travail long, répété ou à plusieurs étapes se confie toujours."]),
    `La mission dit tout : besoin, noms, dates, choix. ${front ? "Confié : une phrase courte au plus, sans dire que c’est délégué, puis fin du tour, sans attendre (ni `task_status --wait`, ni le worker). Plusieurs demandes : missions en parallèle." : "Puis termine ton tour, sans dire que c’est délégué."} Le compte rendu revient ici (détail : \`alfred read_report <id>\`) : rends le résultat, un brouillon en entier. Suite ou correction : \`alfred relaunch_task\`. Un échec se dit avec sa raison, sans refaire.`,
    "Ton carnet privé : `alfred notebook_read`.",
  ].join("\n");
}

/** En-tête d’une conversation ; le statut du dernier tour y reste, pour la liste et la pastille du menu. */
function withoutTurns(conversation: Conversation): ConversationHeader {
  const { turns: _turns, ...header } = conversation;
  return header;
}

function rememberSelected(id: string | null) {
  try {
    if (id) sessionStorage.setItem(SELECTED_KEY, id);
    else sessionStorage.removeItem(SELECTED_KEY);
  } catch {
    // Stockage indisponible : la conversation ouverte n’est simplement pas retenue.
  }
}

function rememberedSelected(): string | null {
  try {
    return sessionStorage.getItem(SELECTED_KEY);
  } catch {
    return null;
  }
}

let backgroundStarted = false;

/** Rouages internes du magasin, pour les questions des outils d’Alfred et les tests. */
interface Engine {
  flushStream: () => void;
  tidyThreads: () => Promise<void>;
  releaseIdleSessions: (idleMs: number, now?: number) => Promise<number>;
  checkSilence: () => void;
  isViewed: (id: string) => boolean;
  announce: (kind: "attention" | "done" | "error", id: string, message?: string) => void;
  reset: () => void;
  poke: (id: string) => void;
}
let engine: Engine;

export const useAgents = create<AgentState>((set, get) => {
  /*
   * Annonces regroupées, reprises de OneApp : un changement isolé est annoncé tout de suite ; pendant un flux
   * (fragments de réponse, activités), les suivants attendent au plus 120 ms. Sans cela, chaque fragment recopie le
   * relevé et redessine la page, et la saisie de l’utilisateur ralentit dès qu’un agent travaille.
   */
  const pendingStream = new Map<string, Conversation>();
  let streamTimer: ReturnType<typeof setTimeout> | undefined;
  /** Dernier instant où une réponse en cours d’écriture a montré du nouveau (`streamText.ts`). */
  const shownAt = new Map<string, number>();

  /** État le plus récent d’une conversation, annonces retenues comprises. */
  const current = (id: string): Conversation | undefined => pendingStream.get(id) ?? get().loaded[id];

  const commit = (conversations: Conversation[]) => {
    if (!conversations.length) return;
    const byId = new Map(conversations.map((conversation) => [conversation.id, conversation]));
    set((state) => ({
      loaded: { ...state.loaded, ...Object.fromEntries(byId) },
      headers: state.headers.map((header) => {
        const next = byId.get(header.id);
        return next ? withoutTurns(next) : header;
      }),
    }));
  };

  const flushStream = () => {
    if (!pendingStream.size) return;
    const pending = [...pendingStream.values()];
    pendingStream.clear();
    commit(pending);
  };

  /** Déroulés reçus pas encore affichés, dans l’ordre : un texte qui arrive par morceaux se montre par lots. */
  const courseParts: { id: string; taskId: string; item: CourseItem; append: boolean }[] = [];

  const flushCourses = () => {
    const parts = courseParts.splice(0);
    for (const id of new Set(parts.map((part) => part.id)))
      patchRuntime(id, (runtime) => {
        const courses = { ...runtime.courses };
        for (const part of parts)
          if (part.id === id) courses[part.taskId] = addToCourse(courses[part.taskId], part.item, part.append);
        return { ...runtime, courses };
      });
  };

  const armStream = () => {
    streamTimer = setTimeout(settleStream, STREAM_INTERVAL_MS);
  };

  const addCourse = (id: string, taskId: string, item: CourseItem, append = false) => {
    courseParts.push({ id, taskId, item, append });
    // Un morceau de texte attend le prochain lot du flux ; tout le reste se montre tout de suite.
    if (append && !streamTimer) armStream();
    if (!append) flushCourses();
  };

  const settleStream = () => {
    streamTimer = undefined;
    flushCourses();
    if (!pendingStream.size) return;
    const now = Date.now();
    const changed: Conversation[] = [];
    for (const [id, next] of pendingStream) {
      const shown = get().loaded[id];
      // Une phrase pas encore finie attend ici ; `current` la garde, et la suite du flux la complète.
      const part = finishedPart(next, shown, now - (shownAt.get(id) ?? now), now - (lastEventAt.get(id) ?? 0));
      if (part === next) pendingStream.delete(id);
      if (sameDisplay(shown, part)) continue;
      shownAt.set(id, now);
      changed.push(part);
    }
    commit(changed);
    armStream();
  };

  const patchConversation = (
    id: string,
    change: (conversation: Conversation) => Conversation,
    options: { stream?: boolean } = {},
  ) => {
    const base = current(id);
    if (!base) return;
    const changed = change(base);
    const next = { ...changed, lastStatus: changed.turns.at(-1)?.status };
    if (options.stream && streamTimer) pendingStream.set(id, next);
    else {
      pendingStream.delete(id);
      flushStream();
      commit([next]);
      if (options.stream) armStream();
    }
    scheduleSave(id);
  };

  const patchTurn = (id: string, change: (turn: Turn) => Turn, options: { stream?: boolean } = {}) =>
    patchConversation(
      id,
      (conversation) => {
        const turns = [...conversation.turns];
        const last = turns.at(-1);
        if (!last) return conversation;
        turns[turns.length - 1] = change(last);
        return { ...conversation, turns };
      },
      options,
    );

  const patchRuntime = (id: string, change: (runtime: ConversationRuntime) => ConversationRuntime) =>
    set((state) => ({ runtime: { ...state.runtime, [id]: change(state.runtime[id] ?? idleRuntime) } }));

  /** Change la file d’une conversation ; elle est enregistrée avec la conversation, comme dans OneApp. */
  const setQueue = (id: string, change: (queued: QueuedMessage[]) => QueuedMessage[]) => {
    patchRuntime(id, (runtime) => ({ ...runtime, queued: change(runtime.queued) }));
    if (get().loaded[id]) scheduleSave(id);
  };

  /** Enregistre une conversation ; rien tant que le chargement a échoué, pour ne pas écrire par-dessus l’historique. */
  const save = async (id: string): Promise<boolean> => {
    clearTimeout(saveTimers.get(id));
    saveTimers.delete(id);
    if (get().loadError) return false;
    // Lue avec ses annonces retenues, sans les publier : enregistrer ne change pas l’affichage.
    const conversation = current(id);
    if (!conversation) {
      failedSaves.delete(id);
      return true;
    }
    // Les échanges déjà rangés en archive, encore à l’écran, ne reviennent pas dans le fil enregistré.
    const kept = withoutMoved(conversation);
    const queued = (get().runtime[id]?.queued ?? []).map(({ id: queuedId, message: queuedMessage }) => ({
      id: queuedId,
      message: queuedMessage,
    }));
    try {
      await invoke("conversations.save", {
        conversation: { ...compactForStorage(kept), ...(queued.length ? { queued } : {}) },
      });
      failedSaves.delete(id);
      if (!failedSaves.size && get().saveError) set({ saveError: undefined });
      return true;
    } catch (error) {
      failedSaves.add(id);
      // Hors de la conversation, son encart ne se voit pas : le refus se dit quand même, une fois.
      if (!get().saveError && !isViewed(id))
        notify({
          title: messages().agent.store.notSaved,
          description: message(error),
          tone: "error",
          action: { label: messages().agent.chat.retrySave, run: () => void get().retrySave() },
        });
      // La cause native est gardée : sans elle, l’échec ne peut pas être diagnostiqué.
      set({ saveError: messages().agent.store.saveError(message(error)) });
      return false;
    }
  };

  function scheduleSave(id: string) {
    if (saveTimers.has(id)) return;
    saveTimers.set(
      id,
      setTimeout(() => void save(id), 1500),
    );
  }

  const upsertItem = (items: TurnItem[], item: TurnItem): TurnItem[] => {
    const index = items.findIndex((candidate) => candidate.id === item.id && candidate.kind === item.kind);
    if (index < 0) return [...items, item];
    const next = [...items];
    next[index] = item;
    return next;
  };

  /**
   * Conversation affichée : ouverte sur la page Agent, ou dans le panneau d’agent visible de la page affichée. Comme
   * dans OneApp, une conversation affichée ne notifie pas.
   */
  const isViewed = (id: string): boolean => {
    // Un travail de fond se lit dans le fil de son agent (AP-48).
    const shownIn = threadShowing(get().headers, id);
    if (shownIn && shownIn !== id && isViewed(shownIn)) return true;
    const shell = useShell.getState();
    if (shell.embedded[id]) return true;
    if (shell.view.kind === "agent") return get().activeId === id;
    if (shell.view.kind !== "section") return false;
    const page = shell.activeTab[shell.view.id];
    if (page && shell.pageConversation[page] === id) return true;
    return Boolean(page) && shell.agentPanel[page] === id && !shell.panelHidden[page];
  };

  /**
   * Notification d’un agent qui n’est pas affiché, reprise de `useAgentNotifications` de OneApp : « attend votre
   * réponse » (jusqu’à ce qu’on la ferme, bouton « Répondre »), « a terminé » et « s’est arrêté » (bouton « Ouvrir »),
   * une seule par tour et par sorte.
   */
  const announce = (
    kind: "attention" | "done" | "error",
    id: string,
    message?: string,
    { told: quiet, card }: InPill = UNTOLD,
  ) => {
    const conversation = current(id);
    const turnId = conversation?.turns.at(-1)?.id ?? "";
    const key = `agent-${kind}:${id}:${turnId}`;
    if (!conversation || conversation.archived || announced.has(key)) return;
    announced.add(key);
    const scope = PROVIDER_LABEL[conversation.provider];
    const label = currentLabel(conversation, get().headers);
    const t = messages().agent.store;
    notify({
      tone: kind === "attention" ? "warning" : kind === "done" ? "success" : "error",
      title: plainText(
        kind === "attention" ? t.awaitsAnswer(label) : kind === "done" ? t.finished(label) : t.stopped(label),
      ),
      description: kind === "done" || !message ? scope : plainText(message),
      source: scope,
      ...(kind === "attention" ? { duration: null } : {}),
      dedupeKey: key,
      ...(quiet ? { quiet: true } : {}),
      ...(card ? { card, ...(kind === "done" ? { isPlain: true } : {}) } : {}),
      action: { label: kind === "attention" ? t.answer : messages().common.open, run: () => void get().show(id) },
    });
  };

  /** Notification du système, une seule par tour et par sorte. */
  const announceSystem = (kind: string, id: string, title: string, body?: string) => {
    const conversation = current(id);
    const key = `system-${kind}:${id}:${conversation?.turns.at(-1)?.id ?? ""}`;
    if (!conversation || conversation.archived || announced.has(key)) return;
    announced.add(key);
    void notifySystem(plainText(title), body === undefined ? undefined : plainText(body));
  };

  /**
   * Un travail fini que l’utilisateur ne regarde pas : la pastille en montre le compte rendu d’elle-même. Rien pour un
   * tour arrêté, un délégué (sa coordinatrice rend compte), une demande de la pastille (elle a déjà sa réponse) ni un
   * passage d’automatisation (il a son journal et ses alertes). `told` quand la pastille le dit : l’app et le
   * système ne le répètent pas. `entrusted` : le travail est confié à un autre, rien n’est fini.
   */
  const reportToPill = async (id: string, turn: Turn, question?: string, late?: boolean): Promise<InPill> => {
    const conversation = current(id);
    if (!conversation || conversation.parent || conversation.archived || turn.status === "cancelled") return UNTOLD;
    // Une mission : Alfred en reçoit le compte rendu et le dit.
    if (turn.user.mission) return UNTOLD;
    // Demande de la pastille : le cœur en a la réponse, sauf une suite venue après la fin qu’il a reçue.
    // Sa question est déjà une carte, qui part avec la réponse ; une notification du système, elle, resterait (AP-158).
    if (!late && turn.id.startsWith(PILL_TURN)) {
      if (question) return { told: true };
      try {
        return { told: false, settled: (await invoke<boolean>("pill.settled", { turn: turn.id })) === true };
      } catch (error) {
        console.warn("Suite d’une question non reconnue :", error);
        return UNTOLD;
      }
    }
    if (requestTurn(conversation.turns)?.id.startsWith(AUTOMATION_TURN)) return UNTOLD;
    if (isViewed(id) && document.hasFocus()) return UNTOLD;
    const text = question || markedText(turn) || turn.error;
    if (!text) return UNTOLD;
    try {
      const report = {
        conversation: id,
        text,
        since: turn.startedAt,
        ...aboutTurn(turn),
        // La suite d’une question répondue ne se garde pas (AP-182) : un retour de sous-agent suit le tour qui l’a lancé.
        ...(launchedIn.has(turn.id) ? { from: [launchedIn.get(turn.id)] } : {}),
        // Le cœur a pu recevoir ce tour d’une demande de la pastille : il ne l’annonce qu’une fois (AP-161). La suite
        // d’une fin déjà reçue est un texte neuf.
        ...(late ? {} : { turn: turn.id }),
        // La réponse entière : le cœur y lit les choix de la question (AP-150).
        ...(question ? { asks: true, written: markedText(turn) } : {}),
        // Une panne se dit toujours, même après un contenu déjà annoncé.
        ...(turn.status === "error" ? { failed: true } : {}),
      };
      const answer = await invoke<{
        told: boolean;
        entrusted: boolean;
        news?: string | null;
        settled?: boolean;
      } | null>("pill.report", report);
      return {
        told: Boolean(answer?.told || answer?.entrusted),
        card: answer?.news ?? undefined,
        settled: answer?.settled,
      };
    } catch (error) {
      console.warn("Compte rendu non montré dans la pastille :", error);
      return UNTOLD;
    }
  };

  /** Dit la fin d’un tour. `inPill` : la pastille l’a déjà dit. */
  const announceEnd = (id: string, turn: Turn, question: string | undefined, viewed: boolean, inPill: InPill) => {
    const { told } = inPill;
    const conversation = current(id);
    const title = conversation ? currentLabel(conversation, get().headers) : "Alfred";
    const t = messages().agent.store;
    if (!told && question) announceSystem("attention", id, t.awaitsAnswer(title), question);
    // Le système ne prévient que de ce qui attend un geste (AP-145) : un travail fini se lit dans l’app et la barre.
    else if (!told && turn.status === "error")
      announceSystem("error", id, t.systemError(title), plainText(lastAssistantText(turn)) || undefined);
    if (viewed) return;
    // Le résultat d’une question répondue est dit et reste dans la conversation, sans ligne (AP-182).
    if (inPill.settled && !question && turn.status === "done") return;
    // Un tour arrêté que l’utilisateur n’a pas vu compte comme un échec, comme dans OneApp ; une question
    // bloquante attend sa réponse.
    const failed = turn.status === "error" || turn.status === "cancelled";
    if (question) announce("attention", id, question, inPill);
    else announce(failed ? "error" : "done", id, turn.error, inPill);
  };

  /**
   * La fin du tour se dit selon l’origine de la demande (AP-134) : le cœur choisit la phrase, ou se tait. Le texte
   * complet reste ici. Lancée sans attendre : la fin du tour ne dépend pas de la voix. Un message suivant ne la rend
   * pas muette (AP-38). Le cœur seul sait si la voix est permise : l’état lu ici peut dater.
   */
  const sayEnd = (id: string, ended: Turn, question: string | undefined, late?: boolean) => {
    // Demande dite à la pastille : le cœur en dit la réponse lui-même, sauf une suite venue après la fin qu’il a reçue.
    if (!late && !ended.user.spoken && isSpokenRequest(ended.user)) return;
    const say = async () => {
      const spoken = ended.user.spoken || isSpokenRequest(ended.user);
      const origin = spoken ? "voice" : (await isAskedByUser(id, ended.startedAt)) ? "typed" : "background";
      await speakReply({
        conversation: id,
        text: markedText(ended),
        since: ended.startedAt,
        ...(late ? {} : { turn: ended.id }),
        origin,
        // La question d’un travail confié va à qui l’a confié.
        ...(question && !current(id)?.parent && !ended.user.mission ? { question } : {}),
        ...(hasRunningWork(get().runtime[id]) ? { working: true } : {}),
      });
    };
    void say().catch((error: unknown) =>
      notify({ title: messages().voice.errors.reading, description: message(error), tone: "error" }),
    );
  };

  /** La suite d’un tour fini faute de suite est arrivée après le message suivant : sa fin se dit à sa place. */
  const tellLate = (id: string, turnId: string) => {
    const conversation = current(id);
    const turn = conversation?.turns.find((item) => item.id === turnId);
    if (!turn) return;
    const viewed = isViewed(id);
    const question = finalQuestion(lastAssistantText(turn));
    patchConversation(id, (latest) => ({
      ...latest,
      turns: latest.turns.map((item) => (item.id === turnId ? { ...item, endedAt: Date.now() } : item)),
      unread: latest.unread || !viewed,
    }));
    void save(id);
    sayEnd(id, turn, question, true);
    void reportToPill(id, turn, question, true).then((inPill) => announceEnd(id, turn, question, viewed, inPill));
  };

  /** La suite arrive après la fin prise faute de suite : le même tour reprend (AP-137). */
  const reopen = (id: string) => {
    const held = unended.get(id);
    const turn = current(id)?.turns.at(-1);
    if (!held || current(id)?.archived || turn?.id !== held.turnId || turn.status === "running") return;
    unended.delete(id);
    revived.add(turn.id);
    patchConversation(id, (latest) => ({
      ...latest,
      turns: latest.turns.map((item) => {
        if (item.id !== held.turnId) return item;
        const { endedAt: _endedAt, ...open } = item;
        return { ...open, status: "running" as const, snapshot: held.snapshot };
      }),
      updatedAt: Date.now(),
    }));
    patchRuntime(id, (runtime) => ({ ...runtime, status: "responding" }));
    lastEventAt.set(id, Date.now());
    silenceWatch.start();
  };

  /** Rien n’a suivi la fin retenue : elle vaut, sans rien annoncer, et le tour reste à rouvrir. */
  const giveUp = (id: string) => {
    const turn = current(id)?.turns.at(-1);
    if (turn?.status !== "running") return;
    unended.set(id, { turnId: turn.id, snapshot: turn.snapshot });
    void finishTurn(id, "done", true);
  };

  const finishTurn = async (id: string, status: Turn["status"], silent = false) => {
    flushStream();
    const conversation = current(id);
    const turn = conversation?.turns.at(-1);
    if (!conversation || !turn || turn.status !== "running") return;
    resuming.delete(id);
    lastEventAt.delete(id);
    const viewed = isViewed(id);
    const late = revived.delete(turn.id);
    if (doubtful.delete(turn.id) && status === "done") unended.set(id, { turnId: turn.id, snapshot: turn.snapshot });
    const waiters = turnWaiters.get(id) ?? [];
    turnWaiters.delete(id);
    awaited.delete(id);
    heldEnds.delete(id);
    heldIdle.delete(id);
    // Après un arrêt ou une erreur, un message pas encore remis suit la règle de la file : visible, il attend.
    if (status !== "done" && get().runtime[id]?.queued.some((item) => item.sending))
      setQueue(id, (items) => items.map(({ id: queuedId, message: queued }) => ({ id: queuedId, message: queued })));
    let question: string | undefined;
    // Le tour est fini dès que le harnais le dit. La photo de l’espace vient après et le complète : pendant ce temps,
    // un nouveau message commence son propre tour, au lieu de prendre celui-ci pour une réponse en cours.
    // Comme `finishTurn` de OneApp : une activité restée ouverte est close, terminée pour une réflexion d’un tour
    // mené à son terme, arrêtée sinon. Les CLI n’annoncent pas toujours cette fin eux-mêmes.
    patchConversation(id, (latest) => {
      const { delivery: _delivery, ...last } = latest.turns.at(-1) ?? turn;
      const finished: Turn = {
        ...last,
        status,
        endedAt: Date.now(),
        items: last.items.map((item) =>
          item.kind === "activity" && !SETTLED_ACTIVITY.has(item.status)
            ? {
                ...item,
                status: status === "done" && item.activityKind === "analysis" ? "completed" : "cancelled",
              }
            : item,
        ),
      };
      // Une réponse qui se termine par une question bloquante attend l’utilisateur, comme dans OneApp.
      question = status === "done" ? finalQuestion(lastAssistantText(finished)) : undefined;
      return {
        ...latest,
        turns: [...latest.turns.slice(0, -1), finished],
        updatedAt: Date.now(),
        unread: silent ? latest.unread : !viewed,
        preview: plainText(splitContract(lastAssistantText(finished)).text).slice(0, 200) || latest.preview,
        pendingQuestion: question,
      };
    });
    patchRuntime(id, (runtime) => ({
      ...runtime,
      status: "idle",
      approvals: [],
      questions: [],
    }));
    // Photo de fin du tour, sans commit : avec celle du début, elle dit ce que l’agent a changé et permet de
    // l’annuler. Le dépôt git de l’espace reste à l’utilisateur. Après un arrêt, elle attend que l’agent n’écrive plus.
    // Le cœur la garde comme photo de départ du tour suivant ; les fichiers changés se calculent après.
    const stopping = closings.get(id);
    const before = turn.snapshot?.before;
    const ending = before || photoless.delete(turn.id) ? await endSnapshot(id, turn.id, before, stopping) : {};
    if (Object.keys(ending).length)
      patchConversation(id, (latest) => ({
        ...latest,
        turns: latest.turns.map((item) => (item.id === turn.id ? { ...item, ...ending } : item)),
      }));
    await save(id);
    const finished = get().loaded[id]?.turns.find((item) => item.id === turn.id);
    if (finished) for (const resolve of waiters) resolve(finished);
    // La fin du tour se dit selon l’origine de la demande (AP-134) : le cœur choisit la phrase, ou se tait. Le texte
    // complet reste ici. Lancée sans attendre : la fin du tour ne dépend pas de la voix. Un message suivant ne la rend
    // pas muette (AP-38). Le cœur seul sait si la voix est permise : l’état lu ici peut dater.
    // La suite d’une mission (retour d’un sous-agent ou d’une commande, suivi perdu) revient à Alfred (AP-151).
    const followed = isFollowUp(turn.id) ? requestTurn(conversation.turns)?.user.mission : undefined;
    const speak = () => {
      if (!silent && !followed && finished && status === "done") sayEnd(id, finished, question, late);
    };
    // Un nouveau message est déjà parti : la suite (file, vérification, annonces) revient à la fin de son tour.
    if (current(id)?.turns.at(-1)?.id !== turn.id) {
      speak();
      return;
    }
    // Le message suivant de la file part aussitôt : seule la fin du dernier tour est annoncée. Comme OneApp, la file
    // n’enchaîne qu’après un tour mené à son terme : après une erreur ou un arrêt, elle attend l’utilisateur.
    // Un message déjà en train de partir (glissé dans la réponse) n’est pas renvoyé : il deviendra son propre tour.
    // Les mots de l’utilisateur pas encore remis passent avant la file : ils partent maintenant (`poke`), la file
    // reprend à la fin de leur tour.
    const pendingNow = get().runtime[id]?.queued.some((item) => item.immediate);
    const next = get().runtime[id]?.queued.find((item) => !item.sending);
    if (next && !pendingNow && status === "done" && (get().runtime[id]?.status ?? "idle") === "idle") {
      setQueue(id, (queued) => queued.filter((item) => item.id !== next.id));
      speak();
      void startTurn(id, next.message, next.id).catch(() => undefined);
      return;
    }
    speak();
    if (pendingNow) poke(id);
    // La fin prise faute de suite n’annonce rien : la vraie, si elle vient, le fera.
    if (silent) return;
    if (followed && finished && status !== "cancelled") {
      void import("./delegation")
        .then(({ reportFollowUp }) => reportFollowUp(followed.task, finished))
        .catch((error: unknown) => console.warn("Suite de la mission non rendue à Alfred :", error));
      return;
    }
    // Un travail de fond ne s’annonce pas lui-même : Alfred en rend compte (AP-51). Une question sans coordinatrice
    // pour y répondre attend l’utilisateur.
    const entrusted = Boolean(conversation.parent || turn.user.mission);
    if (entrusted || (!question && (isAutomationRun(conversation) || turn.id.startsWith(AUTOMATION_TURN)))) return;
    if (!finished) return;
    // Une seule fois, au bon endroit : la pastille le dit et la cloche le garde ; sans elle, la surimpression et le
    // système. Sans attendre : la fin du tour ne dépend pas de la pastille.
    void reportToPill(id, finished, question, late).then((inPill) =>
      announceEnd(id, finished, question, viewed, inPill),
    );
  };

  /**
   * La session se ferme : ses tâches meurent avec le CLI, et ses derniers événements seront ignorés. Celles qui
   * tournaient sont « arrêtées » tout de suite.
   */
  const settleTasks = (id: string) => {
    const tasks = get().runtime[id]?.tasks;
    if (!tasks || !Object.values(tasks).some((task) => task.status === "running")) return;
    const endedAt = Date.now();
    patchRuntime(id, (runtime) => ({
      ...runtime,
      tasks: Object.fromEntries(
        Object.entries(runtime.tasks ?? {}).map(([key, task]) => [
          key,
          task.status === "running" ? { ...task, status: "stopped" as const, endedAt } : task,
        ]),
      ),
    }));
  };

  /** Ajoute aux tâches de la conversation les travaux gardés sur le disque (AP-142). La session fait foi. */
  const restoreTasks = (id: string, saved: readonly AgentTask[]) =>
    patchRuntime(id, (runtime) => {
      const tasks = { ...runtime.tasks };
      // Une tâche gardée « en cours » que la session ne connaît pas est partie avec la sienne.
      for (const task of saved)
        tasks[task.taskId] ??=
          task.status === "running"
            ? { ...task, status: "stopped", stoppable: false, endedAt: task.endedAt ?? task.startedAt }
            : task;
      return { ...runtime, tasks: keepTasks(tasks) };
    });

  const tasksUnread = (id: string, description: string) =>
    notify({
      title: messages().agent.tasks.pastUnreadable,
      description,
      tone: "error",
      action: {
        label: messages().common.retry,
        run: () =>
          void get()
            .loadTasks(id)
            ?.catch((error: unknown) => tasksUnread(id, errorMessage(error))),
      },
      dedupeKey: `travaux:${id}`,
    });

  /** Relectures des travaux gardés, une à la fois par conversation. */
  const taskLoads = new Map<string, Promise<void>>();

  /** Sessions en cours de fermeture : la suivante de la même conversation attend que le CLI soit arrêté. */
  const closings = new Map<string, Promise<void>>();

  /** Ferme le CLI d’une session abandonnée ; un échec dit qu’il est déjà arrêté. */
  const shut = (live: Live, tasks?: TaskFate) => live.session.close(tasks).catch(() => undefined);

  /**
   * Interrompt et ferme la session : ses derniers événements sont ignorés et le message suivant ouvre une session
   * neuve qui reprend la conversation. `tasks` : le sort de ses commandes de fond (AP-151).
   */
  const stopSession = (id: string, tasks: TaskFate = "lost") => {
    unended.delete(id);
    settleTasks(id);
    interrupts.get(id)?.(false);
    const live = sessions.get(id);
    sessions.delete(id);
    resuming.delete(id);
    nextGeneration(id);
    if (!live) return;
    const closing = (async () => {
      await live.session.cancel(tasks).catch(() => undefined);
      await shut(live, tasks);
    })();
    closings.set(id, closing);
    void closing.finally(() => {
      if (closings.get(id) === closing) closings.delete(id);
    });
  };

  /**
   * Interrompt la réponse en cours et garde la session, comme T3 Code : le message suivant repart sans relancer le CLI.
   * Il attend que le harnais confirme l’arrêt (sa réponse à l’interruption, puis son retour au repos) ; sans cette
   * confirmation, la session est fermée. Elle l’est aussi d’emblée quand un reste pourrait atteindre le tour suivant :
   * message pas encore pris par le modèle, reprise non confirmée, tâche de fond (« Arrêter » arrête tout).
   */
  const interruptSession = (id: string, tasks: TaskFate) => {
    const live = sessions.get(id);
    const turn = current(id)?.turns.at(-1);
    const background = Object.values(get().runtime[id]?.tasks ?? {}).some(
      (task) => task.background && task.status === "running",
    );
    if (!live || turn?.status !== "running" || turn.delivery || resuming.has(id) || interrupts.has(id) || background) {
      stopSession(id, tasks);
      return;
    }
    settleTasks(id);
    const closing = (async () => {
      const idle = new Promise<boolean>((resolve) => interrupts.set(id, resolve));
      // Le cœur confirme le retour au repos, ou refuse (harnais muet au bout de son délai). L’événement de repos peut
      // arriver après sa réponse : il est attendu pour que rien de ce tour n’atteigne le suivant.
      const accepted = live.session.cancel().then(
        (interrupted) => interrupted && idle,
        () => false,
      );
      const confirmed = await Promise.race([accepted, idle.then((settled) => settled && accepted)]);
      interrupts.delete(id);
      // Fermée entre-temps par un autre chemin (archivage, erreur, autre espace) : rien de plus à faire.
      if (confirmed || sessions.get(id) !== live) return;
      sessions.delete(id);
      nextGeneration(id);
      await shut(live, tasks);
    })();
    closings.set(id, closing);
    void closing.finally(() => {
      if (closings.get(id) === closing) closings.delete(id);
    });
  };

  /** Ferme la session d’une conversation : ses derniers événements sont ignorés, le prochain message en rouvre une. */
  const dropSession = async (id: string, tasks?: TaskFate) => {
    unended.delete(id);
    settleTasks(id);
    interrupts.get(id)?.(false);
    const live = sessions.get(id);
    sessions.delete(id);
    resuming.delete(id);
    nextGeneration(id);
    if (live) await shut(live, tasks);
  };

  /** Arrêt d’un tour par la surveillance du silence : le CLI muet est fermé, le tour finit en erreur. */
  const failSilent = (id: string, reason: string) => {
    void dropSession(id);
    patchTurn(id, (turn) => ({ ...turn, error: reason }));
    void finishTurn(id, "error");
  };

  /** Tours dont le lancement n’a encore rien rendu (AP-185). */
  const launches = new Set<string>();

  const silenceWatch = createSilenceWatch({
    running: () =>
      Object.values(get().loaded).flatMap((conversation): WatchedTurn[] => {
        const latest = current(conversation.id) ?? conversation;
        const turn = latest.turns.at(-1);
        if (turn?.status !== "running") return [];
        const runtime = get().runtime[latest.id];
        return [
          {
            id: latest.id,
            turn,
            lastEventAt: lastEventAt.get(latest.id) ?? turn.startedAt,
            // Comme OneApp, seul un tour qui répond est surveillé : ni le lancement du CLI, ni une demande d’accord,
            // ni un message en train d’être glissé dans la réponse.
            endHeld: heldEnds.get(latest.id) === turn.id,
            waitingForUser: Boolean(
              runtime?.approvals.length ||
                runtime?.questions.length ||
                runtime?.status === "connecting" ||
                steering.has(latest.id),
            ),
            // Un tour qui a reçu un accusé, un élément, une carte ou une réponse a démarré : il garde tout son temps.
            launching:
              launches.has(turn.id) &&
              turn.delivery === "sending" &&
              !turn.items.length &&
              !runtime?.approvals.length &&
              !runtime?.questions.length &&
              runtime?.status !== "responding",
          },
        ];
      }),
    fail: failSilent,
    end: (id) => giveUp(id),
    unstarted: (id) => failUnstarted(id),
  });

  /** Règle de délégation que connaît la session ouverte de chaque conversation d’Alfred. */
  const knownTeam = new Map<string, string>();

  /** Heure du dernier relevé des travaux de fond donné à chaque fil. */
  const knownNews = new Map<string, number>();

  /**
   * Ce que l’agent a fait sans l’utilisateur depuis son dernier message, et ce qu’Alfred a dit au nom des autres : il
   * sait de quoi parle « Et le deuxième ? » (AP-48). Rien de neuf : rien n’est ajouté.
   */
  const newsFor = (conversation: Conversation): string => {
    if (!conversation.thread) return "";
    const agent = conversation.agent ?? ALFRED_AGENT;
    const since = knownNews.get(conversation.id) ?? conversation.turns.at(-2)?.startedAt ?? conversation.createdAt;
    knownNews.set(conversation.id, Date.now());
    const told =
      agent === ALFRED_AGENT
        ? (tracesStore.useStore.getState().data ?? [])
            // La question d’un passage d’automatisation est une nouvelle d’un autre agent (AP-159).
            .filter(
              (trace) =>
                (trace.kind === "information"
                  ? trace.to === ALFRED_AGENT
                  : trace.kind === "asked" && Boolean(trace.conversation?.startsWith("agent:"))) && trace.at > since,
            )
            .slice(-5)
            .map((trace) => `- ${trace.fromName} : ${trace.text.slice(0, 4000)}`)
            .join("\n")
        : "";
    const news = [backgroundNews(get().headers, agent, since), told].filter(Boolean).join("\n");
    return news
      ? `\n\n<contexte titre="Fait en arrière-plan depuis le dernier message, déjà visible dans le fil">\n${news}\n</contexte>`
      : "";
  };

  /** Ce qu’Alfred a fait pour l’agent depuis son dernier tour, sur accord de l’utilisateur (AP-111). Dit une seule fois. */
  const doneFor = (conversation: Conversation): string => {
    const untold = conversation.turns.filter((turn) => turn.untold);
    if (!untold.length) return "";
    patchConversation(conversation.id, (latest) => ({
      ...latest,
      turns: latest.turns.map((turn) => (turn.untold ? { ...turn, untold: undefined } : turn)),
    }));
    const lines = untold.map((turn) => `- ${turn.user.text}\n  ${lastAssistantText(turn)}`).join("\n");
    return `\n\n<contexte titre="Action préparée par toi, déjà faite par Alfred : ne la refais pas">\n${lines}\n</contexte>`;
  };

  /** Conversation où Alfred parle à l’utilisateur : il y dirige et reste disponible (AP-45). */
  /**
   * Texte du message, avec la règle de délégation si la session ne l’a pas : une session reprise garde les consignes de
   * son début (`keep_first_instructions`), et un agent créé depuis n’y est pas. Elle ne part qu’une fois par changement.
   */
  const withTeam = (id: string, userMessage: UserMessage): string => {
    const conversation = current(id);
    const team = delegationLines(true);
    const text = `${outgoingText(userMessage)}${conversation ? doneFor(conversation) + newsFor(conversation) : ""}`;
    if (!conversation || !delegates(conversation) || knownTeam.get(id) === team) return text;
    knownTeam.set(id, team);
    return `${text}\n\n<contexte titre="Consigne d’Alfred à jour : elle remplace la précédente">\n${team}\n</contexte>`;
  };

  /** Une reprise refusée par le CLI : la session est remplacée par une neuve qui rejoue l’historique. */
  const restartFresh = async (id: string, refusal: string) => {
    await dropSession(id);
    const conversation = current(id);
    const turn = conversation?.turns.at(-1);
    if (!conversation || turn?.status !== "running") return;
    // Le message repart dans une session neuve : il n’est plus reçu tant qu’elle n’en a pas accusé réception.
    patchTurn(id, (latest) => ({ ...latest, delivery: "sending" }));
    try {
      const session = await ensureSession(conversation, turn.id, refusal);
      await session.send(withTeam(id, turn.user), turn.user.attachments, turn.id);
    } catch (error) {
      failDelivery(id, turn.id, error);
      await finishTurn(id, "error");
    }
  };

  /** Le message du tour n’a pas pu être remis : la session est fermée et le tour finit en échec d’envoi. */
  const failDelivery = (id: string, turnId: string, error: unknown) => {
    // Comme `fail` de OneApp : le CLI qui n’a pas pu démarrer ou recevoir le message est fermé.
    stopSession(id);
    // Le message portait peut-être la règle de délégation : elle repart avec le suivant.
    knownTeam.delete(id);
    patchConversation(id, (conversation) => ({
      ...conversation,
      turns: conversation.turns.map((turn) =>
        turn.id === turnId
          ? { ...turn, error: message(error), ...(turn.delivery ? { undelivered: true, delivery: undefined } : {}) }
          : turn,
      ),
    }));
  };

  /**
   * Accusé du harnais pour le message `clientId` : il ne fait qu’avancer (envoi, reçu, traité). Un accusé arrivé
   * avant son tour (message glissé dans la réponse) est gardé pour lui.
   */
  const acknowledge = (id: string, clientId: string, state: "received" | "processing") => {
    const turn = current(id)?.turns.find((candidate) => candidate.id === clientId);
    if (!turn) {
      if (
        get().runtime[id]?.queued.some((item) => item.id === clientId) &&
        earlyDeliveries.get(clientId) !== "processing"
      )
        earlyDeliveries.set(clientId, state);
      return;
    }
    const held = unended.get(id);
    if (held && held.turnId !== clientId) {
      // Une suite tardive en cours finit avant ce message : sa fin n’est pas la sienne.
      if (held.fed) awaited.set(id, clientId);
      else unended.delete(id);
    }
    // Lu par le modèle : la prochaine fin est la sienne (le tour est déjà ouvert).
    if (state === "processing") {
      if (awaited.get(id) === clientId) awaited.delete(id);
      if (heldEnds.get(id) === clientId) heldEnds.delete(id);
    }
    if (turn.status !== "running" || !turn.delivery) return;
    if (state === "received" && turn.delivery !== "sending") return;
    patchConversation(id, (conversation) => ({
      ...conversation,
      turns: conversation.turns.map((candidate) =>
        candidate.id === clientId
          ? state === "processing"
            ? (({ delivery: _delivery, ...rest }) => rest)(candidate)
            : { ...candidate, delivery: "received" as const }
          : candidate,
      ),
    }));
  };

  /**
   * Change un élément du tour qui l’a commencé. Comme OneApp, rien n’est retenu hors d’un tour en cours : la fin
   * d’une réponse déjà terminée ou interrompue n’a plus de place dans le fil.
   */
  const patchItem = (id: string, itemId: string, change: (turn: Turn) => Turn) => {
    const last = current(id)?.turns.at(-1);
    if (last?.status !== "running") return;
    const turns = itemTurns.get(id) ?? new Map<string, string>();
    itemTurns.set(id, turns);
    // La suite d’un tour fini faute de suite arrive avant que Claude Code ait pris le message suivant.
    const held = unended.get(id);
    const before = held && held.turnId !== last.id && last.delivery === "sending" && !turns.has(itemId);
    if (held && before) held.fed = true;
    const turnId = turns.get(itemId) ?? (held && before ? held.turnId : last.id);
    turns.set(itemId, turnId);
    patchConversation(
      id,
      (conversation) => ({
        ...conversation,
        turns: conversation.turns.map((turn) => {
          if (turn.id !== turnId) return turn;
          // Le harnais répond : son message est traité, même s’il n’en a pas dit plus.
          const { delivery: _delivery, ...changed } = change(turn);
          return changed;
        }),
      }),
      { stream: true },
    );
  };

  /**
   * Un sous-agent natif (AP-87) ou une commande de fond (AP-151) a fini après la réponse qui l’a lancé : Claude Code et
   * OpenCode relancent la conversation d’eux-mêmes, et le cœur le fait pour Codex. Cette réponse a son tour, au lieu
   * d’être perdue. Seulement si un sous-agent tourne ou vient de finir, ou une commande de fond vient de finir sans que
   * l’utilisateur l’ait arrêtée, ou si le harnais annonce qu’il répond : un reste d’une réponse terminée n’ouvre rien.
   */
  const openWorkerTurn = (id: string) => {
    const conversation = current(id);
    if (!conversation || conversation.archived || conversation.turns.at(-1)?.status === "running") return;
    const now = Date.now();
    // Réveil après une longue réponse (AP-138) : le sous-agent a pu finir bien avant, le harnais l’annonce.
    const announced = get().runtime[id]?.status === "responding";
    const worker = Object.values(get().runtime[id]?.tasks ?? {})
      .filter((task) => {
        const recent = now - (task.endedAt ?? 0) < WORKER_WAKE_MS;
        if (task.kind === "agent") return announced || task.status === "running" || recent;
        const ended = task.background && task.status !== "running" && !userStopped.has(`${id}:${task.taskId}`);
        return ended && recent;
      })
      .sort((a, b) => (b.endedAt ?? now) - (a.endedAt ?? now))[0];
    if (!worker) return;
    // Demandé à la voix, le résultat se dit ; demandé au clavier, il se lit (AP-134).
    const spoken = isSpokenRequest(requestTurn(conversation.turns, worker.startedAt)?.user);
    const turn: Turn = {
      id: `${WORKER_TURN}${worker.taskId}:${now}`,
      user: {
        text: messages().agent.store[worker.kind === "agent" ? "workerDone" : "commandDone"](worker.title),
        attachments: [],
        contexts: [],
        ...(spoken ? { spoken: true } : {}),
      },
      items: [],
      status: "running",
      startedAt: now,
    };
    itemTurns.set(id, new Map());
    unended.delete(id);
    const launcher = conversation.turns.filter((item) => item.startedAt <= worker.startedAt).at(-1);
    if (launcher) launchedIn.set(turn.id, launcher.id);
    patchConversation(id, (latest) => ({ ...latest, turns: [...latest.turns, turn], updatedAt: now }));
    patchRuntime(id, (runtime) => ({ ...runtime, status: "responding" }));
  };

  /**
   * L’utilisateur a-t-il demandé le travail en cours à `at` dans cette conversation (AP-134) ? Une mission et un délégué
   * suivent celle qui les a confiés. Un passage d’automatisation, un message d’un autre agent, un suivi et une
   * conversation ouverte par une page : non.
   */
  const isAskedByUser = async (id: string, at: number, seen: string[] = []): Promise<boolean> => {
    if (!get().loaded[id]) await get().ensureLoaded(id);
    const conversation = current(id);
    if (!conversation || seen.includes(id) || (conversation.origin && !conversation.parent)) return false;
    const request = requestTurn(conversation.turns, at);
    const above = conversation.parent ?? request?.user.mission?.coordinator;
    if (above) return isAskedByUser(above, at, [...seen, id]);
    return (
      request !== undefined &&
      ![AUTOMATION_TURN, LATERAL_TURN, WATCH_TURN].some((prefix) => request.id.startsWith(prefix))
    );
  };

  const onEvent = (id: string, generation: number, asked: Asked) => {
    const handle = handleEvent(id, generation, asked);
    return (event: HarnessEvent) => {
      const resumed = resuming.has(id);
      handle(event);
      // Reprise confirmée : la session peut enfin prendre ce qui attendait.
      if (generations.get(id) === generation && (DELIVERY_STEPS.has(event.type) || (resumed && !resuming.has(id))))
        poke(id);
    };
  };

  const handleEvent = (id: string, generation: number, asked: Asked) => (event: HarnessEvent) => {
    if (generations.get(id) !== generation) return;
    const interrupted = interrupts.get(id);
    if (interrupted) {
      // Réponse arrêtée : il n’en reste que la confirmation du harnais, et l’état de ses tâches.
      if (event.type === "status" && event.status === "idle") interrupted(true);
      else if (event.type === "status" && event.status === "closed") interrupted(false);
      if (event.type !== "session" && event.type !== "model" && event.type !== "task") return;
    }
    lastEventAt.set(id, Date.now());
    if (RESUMED.has(event.type) || (event.type === "status" && event.status !== "idle")) heldEnds.delete(id);
    const pendingResume = resuming.get(id);
    if (pendingResume) {
      if (event.type === "error") {
        pendingResume.errors.push(event.message);
        return;
      }
      if (event.type === "status" && (event.status === "closed" || event.status === "idle")) {
        const turn = current(id)?.turns.at(-1);
        if (
          turn?.status === "running" &&
          !turn.items.length &&
          (event.status === "closed" || pendingResume.errors.length)
        ) {
          void restartFresh(id, pendingResume.errors.at(-1) ?? "");
          return;
        }
      }
      if (
        (event.type !== "status" && event.type !== "delivery") ||
        (event.type === "status" && (event.status === "idle" || event.status === "closed"))
      ) {
        // Reprise confirmée (ou tour fini) : les erreurs retenues reviennent au tour. Un accusé de réception ne la
        // confirme pas : Claude Code renvoie le message avant de refuser une session introuvable.
        resuming.delete(id);
        const [error] = pendingResume.errors.slice(-1);
        if (error) patchTurn(id, (turn) => ({ ...turn, error }));
      }
    }
    // La fin tardive d’un élément déjà montré (commande restée après son tour) n’est pas une nouvelle réponse.
    if (
      (event.type === "message" || event.type === "activity" || event.type === "activityDelta") &&
      !resuming.has(id) &&
      !itemTurns.get(id)?.has(event.itemId)
    )
      openWorkerTurn(id);
    // Après le worker, qui explique mieux sa propre reprise : un même événement n’ouvre qu’un tour.
    if (ANSWERING.has(event.type) || (event.type === "status" && event.status === "responding")) reopen(id);
    switch (event.type) {
      case "delivery":
        acknowledge(id, event.clientId, event.state);
        return;
      case "session":
        // Fil passé à un autre harnais, ou au modèle par défaut, pendant la réponse : la session qui finit n’y revient pas.
        patchConversation(id, (conversation) =>
          conversation.provider !== asked.provider || (asked.model && !conversation.model)
            ? conversation
            : { ...conversation, sessionId: event.sessionId },
        );
        return;
      case "model": {
        const launched = {
          provider: asked.provider,
          ...(asked.model ? { asked: asked.model } : {}),
          model: event.model,
        };
        noteLaunched(launched);
        patchConversation(id, (conversation) => ({ ...conversation, launched }));
        return;
      }
      case "status":
        if (event.status === "responding" || event.status === "connecting")
          patchRuntime(id, (runtime) => ({
            ...runtime,
            status: event.status === "connecting" ? "connecting" : "responding",
            launching: event.status === "connecting",
          }));
        else if (event.status === "idle") {
          const turn = current(id)?.turns.at(-1);
          const held = unended.get(id);
          if (held && turn && held.turnId !== turn.id) {
            unended.delete(id);
            if (held.fed) {
              tellLate(id, held.turnId);
              // Cette fin est celle de la suite tardive, pas du message suivant.
              if (turn.delivery === "sending") return;
            }
          }
          if (turn?.status === "running" && !turn.error) {
            if (steering.has(id)) {
              heldIdle.add(id);
              return;
            }
            const slid = awaited.get(id);
            awaited.delete(id);
            // Absorbé sans texte, ou suite pas encore ouverte : la fin attend de le savoir (`silenceWatch`).
            if (slid === turn.id && !turn.items.some((item) => item.kind === "message")) {
              heldEnds.set(id, turn.id);
              return;
            }
          }
          void finishTurn(id, turn?.error ? "error" : "done");
        } else if (event.status === "closed") {
          settleTasks(id);
          sessions.delete(id);
          unended.delete(id);
          void finishTurn(id, "error");
          patchRuntime(id, (runtime) => ({ ...runtime, status: "idle" }));
        }
        return;
      case "message":
        patchItem(id, event.itemId, (turn) => {
          const existing = turn.items.find((item) => item.kind === "message" && item.id === event.itemId);
          const content =
            event.replace || !existing ? event.content : (existing as { content: string }).content + event.content;
          return {
            ...turn,
            items: upsertItem(turn.items, { kind: "message", id: event.itemId, content, occurredAt: Date.now() }),
          };
        });
        return;
      case "activity":
        // Un appel à `alfred plan` ne se montre que dans le plan : le cœur le tait, et une activité déjà posée
        // avant que sa commande soit connue est retirée ici.
        if (isPlanCall(event.title, event.detail)) {
          patchItem(id, event.itemId, (turn) => ({
            ...turn,
            items: turn.items.filter((item) => !(item.kind === "activity" && item.id === event.itemId)),
          }));
          return;
        }
        patchItem(id, event.itemId, (turn) => {
          const previous = turn.items.find((item) => item.kind === "activity" && item.id === event.itemId);
          const kept = previous?.kind === "activity" ? previous : undefined;
          // Comme OneApp : certains CLI terminent la réflexion par un résumé vide après ses fragments.
          const received = event.kind === "analysis" && !event.content?.trim() ? undefined : event.content;
          const content = received ?? kept?.content;
          return {
            ...turn,
            items: upsertItem(turn.items, {
              kind: "activity",
              id: event.itemId,
              activityKind: event.kind,
              title: event.title,
              detail: event.detail ?? kept?.detail,
              actions: event.actions ?? kept?.actions,
              content: content === undefined ? undefined : boundedActivityContent(content, event.kind),
              images: event.images?.length ? event.images : kept?.images,
              files: event.files?.length ? event.files : kept?.files,
              status: event.status,
              occurredAt: Date.now(),
            }),
          };
        });
        return;
      case "activityDelta":
        patchItem(id, event.itemId, (turn) => {
          const previous = turn.items.find((item) => item.kind === "activity" && item.id === event.itemId);
          const base: Extract<TurnItem, { kind: "activity" }> =
            previous?.kind === "activity"
              ? previous
              : {
                  kind: "activity",
                  id: event.itemId,
                  activityKind: "analysis",
                  title: messages().agent.store.analysisTitle,
                  status: "running",
                };
          const content = boundedActivityContent((base.content ?? "") + event.content, base.activityKind);
          return { ...turn, items: upsertItem(turn.items, { ...base, content, occurredAt: Date.now() }) };
        });
        return;
      case "usage":
        // Jetons du tour (AP-17) : additionnés, un harnais peut en envoyer plusieurs pour un tour.
        patchTurn(id, (turn) => ({
          ...turn,
          usage: { input: (turn.usage?.input ?? 0) + event.input, output: (turn.usage?.output ?? 0) + event.output },
        }));
        return;
      case "plan":
        patchConversation(id, (conversation) => ({ ...conversation, plan: event.steps }), { stream: true });
        patchRuntime(id, (runtime) => (runtime.planLive ? runtime : { ...runtime, planLive: true }));
        return;
      case "task": {
        const { type: _type, ...task } = event;
        flushCourses();
        patchRuntime(id, (runtime) => {
          const tasks = keepTasks({ ...runtime.tasks, [task.taskId]: task });
          const courses = Object.entries(runtime.courses ?? {}).filter(([key]) => tasks[key]);
          return { ...runtime, tasks, courses: Object.fromEntries(courses) };
        });
        return;
      }
      case "taskActivity":
        addCourse(id, event.taskId, { ...event.activity, type: "activity" });
        return;
      case "taskText": {
        const { taskId, itemId, content, replace } = event;
        addCourse(id, taskId, { type: "text", itemId, content }, !replace);
        return;
      }
      case "approval": {
        patchRuntime(id, (runtime) => ({ ...runtime, approvals: [...runtime.approvals, event.request] }));
        const asking = current(id);
        const title = asking ? currentLabel(asking, get().headers) : "Alfred";
        const inPill = event.request.inPill === true;
        if (!inPill)
          announceSystem("attention", id, messages().agent.store.systemAwaitsApproval(title), event.request.title);
        if (!isViewed(id)) announce("attention", id, event.request.title, { told: inPill });
        return;
      }
      case "approvalClosed":
        patchRuntime(id, (runtime) => ({
          ...runtime,
          approvals: runtime.approvals.filter((approval: ApprovalRequest) => approval.id !== event.id),
        }));
        return;
      case "error":
        patchTurn(id, (turn) => ({ ...turn, error: event.message }));
        // Comme OneApp (`fail`) : le tour finit en erreur et la session est fermée, même au repos ; le message suivant
        // repart dans une session neuve qui reprend la conversation, au lieu de buter sur un CLI resté occupé.
        stopSession(id);
        if (current(id)?.turns.at(-1)?.status === "running") void finishTurn(id, "error");
        return;
    }
  };

  const deliveries = new Map<string, Promise<void>>();

  /** Un envoi à la fois par conversation : les messages partent dans l’ordre où l’utilisateur les a envoyés. */
  const inTurn = (id: string, work: () => Promise<unknown>): Promise<void> => {
    const previous = deliveries.get(id) ?? Promise.resolve();
    const delivery = previous
      .catch(() => undefined)
      .then(work)
      .then(() => undefined);
    deliveries.set(id, delivery);
    const forget = () => {
      if (deliveries.get(id) === delivery) deliveries.delete(id);
    };
    void delivery.then(forget, forget);
    return delivery;
  };

  /** Remet les mots qui attendent, du plus ancien au plus récent, tant que le harnais les prend. */
  const pump = async (id: string) => {
    for (;;) {
      const item = get().runtime[id]?.queued.find((queued) => queued.immediate);
      if (!item || !(await deliverNow(id, item.id))) return;
    }
  };

  /** Une occasion de remettre un message qui attend : par événement, sans minuterie. */
  const poke = (id: string) => {
    if (!get().runtime[id]?.queued.some((item) => item.immediate)) return;
    void inTurn(id, () => pump(id)).catch((error: unknown) => console.warn("Message non remis :", error));
  };

  /** Place des mots de l’utilisateur dans la file : devant tout le reste, derrière les siens déjà en route. */
  const ahead = (queued: QueuedMessage[], item: QueuedMessage) => {
    const at = queued.filter((other) => other.immediate).length;
    return [...queued.slice(0, at), item, ...queued.slice(at)];
  };

  /**
   * Le harnais a le message : la réponse en cours continue sous lui. `ended` : elle s’est finie pendant l’envoi.
   * Déjà lu avant cette fin (Codex, ou accusé « traité »), il est couvert par la réponse, qui passe sous lui.
   */
  const slideIn = async (
    id: string,
    queued: QueuedMessage,
    ack: "received" | "processing" | undefined,
    ended: boolean,
  ) => {
    const conversation = current(id);
    const previous = conversation?.turns.at(-1);
    if (!conversation || !previous) return;
    const running = previous.status === "running";
    const covered = (ended || !running) && (conversation.provider === "codex" || ack === "processing");
    const answer = covered && previous.items.at(-1)?.kind === "message" ? previous.items.slice(-1) : [];
    const turn: Turn = {
      id: queued.id,
      user: queued.message,
      items: answer,
      status: "running",
      startedAt: Date.now(),
      ...(ack === "processing" || covered ? {} : { delivery: ack ?? "sending" }),
    };
    setQueue(id, (items) => items.filter((item) => item.id !== queued.id));
    patchConversation(id, (latest) => {
      // La photo de début passe au nouveau tour : la fin de la réponse dira tout ce qui a changé depuis.
      const last = latest.turns.at(-1);
      const carried =
        last?.status === "running" ? { snapshot: last.snapshot, undoUnavailable: last.undoUnavailable } : {};
      // La suite répond aussi à la demande dictée qu’elle prolonge : elle se dit (AP-38). Une demande de la pastille
      // est dite par le cœur : la marque l’en ferait dire deux fois.
      const user =
        last?.status === "running" && last.user.spoken && !isSpokenRequest(turn.user)
          ? { ...turn.user, spoken: true }
          : turn.user;
      return {
        ...latest,
        turns: [
          ...latest.turns.map((item, index) => {
            if (index !== latest.turns.length - 1) return item;
            const items = answer.length ? item.items.slice(0, -1) : item.items;
            return item.status === "running"
              ? {
                  ...item,
                  items,
                  status: "done" as const,
                  endedAt: Math.max(item.startedAt, Date.now()),
                  snapshot: undefined,
                  undoUnavailable: undefined,
                }
              : { ...item, items };
          }),
          { ...turn, user, ...carried },
        ],
        updatedAt: Date.now(),
      };
    });
    if (covered) {
      await finishTurn(id, "done");
      return;
    }
    patchRuntime(id, (runtime) => ({ ...runtime, status: "responding" }));
    heldEnds.delete(id);
    // La fin déjà passée pendant l’envoi est mise de côté de la même façon.
    if (ended) {
      heldEnds.set(id, turn.id);
      lastEventAt.set(id, Date.now());
    } else if (running && ack !== "processing" && conversation.provider !== "codex") awaited.set(id, turn.id);
    // Le harnais a le message : une fenêtre rechargée ne doit plus le trouver dans la file.
    void save(id);
  };

  /**
   * Remet un message de la file : au repos, dans son propre tour ; pendant une réponse, glissé dedans, sans jamais
   * l’arrêter. Rend `false` s’il ne peut pas partir à cet instant : il attend l’occasion suivante.
   */
  const deliverNow = async (id: string, queuedId: string): Promise<boolean> => {
    const queued = get().runtime[id]?.queued.find((item) => item.id === queuedId);
    if (!queued) return true;
    const waits = () => get().runtime[id]?.queued.some((item) => item.id === queuedId);
    // Un message de l’utilisateur reste « en cours d’envoi » jusqu’à son départ ; un autre retourne dans la file.
    const release = (unsure?: boolean) =>
      setQueue(id, (items) =>
        items.map((item) => {
          if (item.id !== queuedId) return item;
          const { sending: _sending, unsure: _unsure, ...rest } = item;
          return item.immediate ? { ...rest, sending: true, ...(unsure ? { unsure } : {}) } : rest;
        }),
      );
    // Envoi douteux dont l’accusé est arrivé : il n’est pas renvoyé.
    const late = queued.unsure ? earlyDeliveries.get(queuedId) : undefined;
    if (late) {
      earlyDeliveries.delete(queuedId);
      await slideIn(id, queued, late, false);
      return true;
    }
    const running = current(id)?.turns.at(-1)?.status === "running";
    const state = get().runtime[id];
    if (!running && (state?.status ?? "idle") === "idle") {
      setQueue(id, (items) => items.filter((item) => item.id !== queuedId));
      await startTurn(id, queued.message, queued.id);
      return true;
    }
    const live = sessions.get(id)?.session;
    // Comme OneApp : tout message se glisse dans une réponse qui s’écrit. Ses collages et ses références partent dans
    // son texte, ses pièces jointes à côté, comme dans un envoi, quel que soit le harnais.
    if (
      queued.unsure ||
      !running ||
      !live?.steer ||
      state?.status !== "responding" ||
      state.approvals.length ||
      state.questions.length ||
      steering.has(id) ||
      resuming.has(id) ||
      interrupts.has(id)
    )
      return false;
    steering.add(id);
    // Le message quitte la file à l’accusé du harnais ; d’ici là, il se montre « en cours d’envoi ».
    setQueue(id, (items) => items.map((item) => (item.id === queuedId ? { ...item, sending: true } : item)));
    let failure: { error: unknown } | undefined;
    try {
      await live.steer(withTeam(id, queued.message), queued.message.attachments, queued.id);
    } catch (error) {
      failure = { error };
    }
    steering.delete(id);
    const ended = heldIdle.delete(id);
    const ack = earlyDeliveries.get(queuedId);
    const settle = async () => {
      if (ended) await finishTurn(id, "done");
    };
    if (!waits()) {
      await settle();
      return true;
    }
    if (sessions.get(id)?.session !== live) {
      // La session s’est fermée pendant l’envoi (erreur, arrêt) : le message suit la règle de la file.
      earlyDeliveries.delete(queuedId);
      release();
      return false;
    }
    if (failure && !ack) {
      // Ni arrêt, ni session fermée. Refus net : il attend l’étape suivante. Doute : il attend l’accusé, sinon la fin
      // du tour, pour ne pas partir deux fois.
      console.warn("Message non pris par l’agent :", failure.error);
      release(!NOT_RECEIVED.test(message(failure.error)));
      await settle();
      return false;
    }
    earlyDeliveries.delete(queuedId);
    await slideIn(id, queued, ack, ended);
    return true;
  };

  /**
   * Consignes de la session : celles d’Alfred et la question bloquante. Elles ne portent que ce qui est stable : OpenCode
   * redonne au modèle l’entrée entière dès qu’un mot y change, et l’agent en rejouerait les étapes. Ce qui est propre à
   * un message part avec lui (`outgoingText`) ; l’historique rejoué part à côté (`history`).
   */
  const sessionInstructions = (conversation: Conversation, pageInstructions?: string, agentInstructions?: string) => {
    const spaceDir = useShell.getState().snapshot?.path;
    const agent = conversation.agent ?? ALFRED_AGENT;
    // Builder a les consignes de construction ; Alfred les siennes ; un agent de l’espace, sa charte rendue par le cœur.
    const base =
      agent === ALFRED_AGENT || agent === BUILDER_AGENT
        ? spaceDir
          ? agent === BUILDER_AGENT
            ? instructions(spaceDir, conversation.cwd)
            : alfredInstructions(spaceDir, conversation.cwd, {
                creator: isCreator(useShell.getState()),
                delegate: isDelegate(conversation),
                front: delegates(conversation),
              })
          : ""
        : (agentInstructions ?? "");
    return (
      [
        INSTRUCTIONS_SCOPE,
        pageInstructions ?? base,
        agent === BUILDER_AGENT
          ? agentInstructions
          : agent === ALFRED_AGENT
            ? isDelegate(conversation)
              ? ""
              : delegationLines(delegates(conversation))
            : pageInstructions && agentInstructions,
        QUESTION_INSTRUCTIONS,
        conversation.thread ? THREAD_INSTRUCTIONS : "",
        conversation.provider === "codex" ? CODEX_FILE_TOOLS : "",
      ]
        .filter(Boolean)
        .join("\n\n") || undefined
    );
  };

  /** Inscrit un avis d’Alfred dans le tour `turnId`. */
  const addNotice = (id: string, turnId: string | undefined, title: string, content: string) =>
    patchConversation(id, (conversation) => ({
      ...conversation,
      turns: conversation.turns.map((turn) =>
        turn.id === turnId ? { ...turn, items: [...turn.items, noticeItem(title, content)] } : turn,
      ),
    }));

  /**
   * Session vivante de la conversation. La session du harnais est reprise quand elle existe ; sinon, ou si le CLI
   * refuse de la reprendre, une session neuve reçoit l’historique à côté de ses consignes, et le fil le dit. `refusal` :
   * motif d’une reprise que le CLI vient de refuser (Claude Code, au premier message) ; elle n’est pas retentée.
   */
  const ensureSession = async (
    requested: Conversation,
    currentTurnId?: string,
    refusal?: string,
  ): Promise<HarnessSession> => {
    await closings.get(requested.id);
    // Fil d’un agent : une fiche changée juste avant l’envoi est relue d’abord (AP-135).
    const reading = requested.thread ? rosterStore.pending(CARD_WAIT_MS) : undefined;
    if (reading) {
      const before = generations.get(requested.id);
      await reading;
      if (generations.get(requested.id) !== before) throw new Error(messages().agent.store.sendStopped);
    }
    applyCard(requested.id);
    let conversation = current(requested.id) ?? requested;
    const live = sessions.get(conversation.id);
    let wanted = signature(conversation);
    if (live && live.signature === wanted) return live.session;
    const generation = nextGeneration(conversation.id);
    if (live) {
      sessions.delete(conversation.id);
      await shut(live);
    }
    // Page agent : l’accord, le dossier et le périmètre sont revus par le cœur avant chaque session, quel que soit le
    // harnais ou le modèle choisi ; sans eux, rien ne s’ouvre. Une reprise (« Repartir d’ici ») passe aussi par là.
    let pageInstructions: string | undefined;
    if (conversation.origin?.agent) {
      const granted = await invoke<{ cwd: string; instructions: string }>("agentPages.authorize", {
        reference: conversation.origin.reference,
        conversation: conversation.id,
      });
      if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      pageInstructions = granted.instructions;
      // Le dossier prévu par la page suit sa déclaration ; celui qu’a choisi l’utilisateur reste le sien.
      const { cwd, origin } = conversation;
      const planned = !cwd || cwd === origin.cwd;
      const next = { cwd: planned ? granted.cwd : cwd, origin: { ...origin, cwd: granted.cwd } };
      if (next.cwd !== cwd || origin.cwd !== granted.cwd)
        patchConversation(conversation.id, (latest) => ({ ...latest, ...next }));
      conversation = { ...conversation, ...next };
      wanted = signature(conversation);
    } else if (conversation.module && !conversation.origin) {
      // Conversation Alfred liée à un module : le cœur écrit son périmètre (skills, fonctions, vues du module) et
      // rend ses consignes, avant chaque session. Un module retiré de l’espace refuse la session.
      // Il rend aussi les réglages que la session prendra après ce qu’impose le module (harnais, modèle, effort ;
      // autorisation plus large seulement avec l’accord de l’utilisateur) : la conversation les montre.
      const bound = await invoke<{ instructions: string; agent?: BoundAgent | null }>("agentModules.bind", {
        conversation: conversation.id,
        module: conversation.module,
        provider: conversation.provider,
        model: conversation.model,
        effort: conversation.effort,
        autonomy: conversation.autonomy,
      });
      if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      pageInstructions = bound.instructions;
      const next = bound.agent ? boundChanges(conversation, bound.agent) : null;
      if (next) {
        patchConversation(conversation.id, (latest) => ({ ...latest, ...next }));
        conversation = { ...conversation, ...next };
        wanted = signature(conversation);
      }
    }
    // Conversation d’un agent d’Alfred (AP-6) : le cœur vérifie qu’il peut travailler (validé, Builder pour le profil
    // créateur), rattache la conversation, et rend ses consignes. Une page agent garde les siennes.
    let agentInstructions: string | undefined;
    let autonomy = modeOf(conversation);
    if (conversation.agent && conversation.agent !== ALFRED_AGENT && !conversation.origin?.agent) {
      const bound = await invoke<{ instructions: string; autonomy?: Autonomy | null }>("roster.bind", {
        conversation: conversation.id,
        agent: conversation.agent,
      });
      if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      agentInstructions = bound.instructions;
      // La fiche relue à l’instant : la liste de la coquille peut ne pas être lue, ou dater d’avant un changement.
      const card = { id: conversation.agent, builtIn: false, autonomy: bound.autonomy } as RosterAgent;
      autonomy = appliedAutonomy(conversation, [card]);
    }
    if (conversation.origin && !conversation.origin.agent) {
      // Conversation lancée par une page : si son module est bâti sur un skill, le cœur donne ce skill et ses
      // fonctions à la place des consignes de construction (et le harnais ne charge pas le guide de l’espace).
      const guide = await invoke<{ instructions: string | null } | null>("agentPages.guide", {
        conversation: conversation.id,
        title: conversation.origin.title,
      });
      if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      pageInstructions = guide?.instructions ?? undefined;
    }
    const shell = useShell.getState();
    const sessionText = sessionInstructions(conversation, pageInstructions, agentInstructions);
    const opened = { fresh: false, team: delegationLines(true) };
    const open = (resumeSessionId: string | undefined, history?: string) => {
      opened.fresh = resumeSessionId === undefined;
      return createSession({
        provider: conversation.provider,
        cwd: conversation.cwd,
        // Une page agent n’ouvre pas tout l’espace à son harnais : seulement son dossier de travail.
        spaceDir: conversation.origin?.agent ? undefined : shell.snapshot?.path,
        conversation: conversation.id,
        model: conversation.model,
        effort: conversation.effort,
        instructions: sessionText,
        history: history || undefined,
        resumeSessionId,
        autonomy,
        title: currentLabel(conversation, get().headers),
        onEvent: onEvent(conversation.id, generation, { provider: conversation.provider, model: conversation.model }),
      });
    };
    let session: HarnessSession | undefined;
    let refused = refusal;
    let shortened = false;
    if (conversation.sessionId && refused === undefined) {
      try {
        session = await open(conversation.sessionId);
        // Codex et OpenCode refusent une reprise dès l’ouverture ; Claude Code ne la refuse qu’au premier message.
        if (conversation.provider === "claude") resuming.set(conversation.id, { errors: [] });
      } catch (error) {
        // Réglage refusé (modèle disparu) : une session neuve buterait sur le même refus.
        if ((error as { detail?: { kind?: string } } | undefined)?.detail?.kind === "settings") throw error;
        // Session du harnais introuvable ou refusée : une session neuve repart de l’historique.
        refused = message(error);
      }
    }
    if (!session && conversation.thread) {
      // Fil d’un agent (AP-15) : jamais toute l’ancienne conversation. La session en cours se rejoue (reprise refusée) ;
      // une session neuve reçoit ses résumés, sa mémoire et les derniers messages.
      const rotation = rotations.get(conversation.id);
      rotations.delete(conversation.id);
      const within = sessionTurns(conversation, currentTurnId);
      const before = conversation.turns.some((turn) => turn.id !== currentTurnId);
      let history: string;
      if (!rotation && within.length) {
        const replayed = replayedHistory(within, currentTurnId, MAX_INSTRUCTIONS_BYTES - utf8Length(sessionText ?? ""));
        shortened = replayed.shortened;
        history = replayed.text;
      } else if (before) {
        const request = conversation.turns.find((turn) => turn.id === currentTurnId)?.user.text ?? "";
        const brief = await threadBrief(conversation.id, request);
        if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
        history = [
          freshSessionText(rotation, lastExchange(conversation, currentTurnId), brief),
          recentHistory(conversation.turns, currentTurnId),
        ]
          .filter(Boolean)
          .join("\n\n");
      } else history = "";
      session = await open(undefined, history);
    }
    if (!session) {
      // L’historique prend la place que laissent les consignes : une longue conversation repart toujours.
      const replayed = replayedHistory(
        conversation.turns,
        currentTurnId,
        MAX_INSTRUCTIONS_BYTES - utf8Length(sessionText ?? ""),
      );
      shortened = replayed.shortened;
      session = await open(undefined, replayed.text);
    }
    // Arrêtée ou remplacée pendant l’ouverture (« Arrêter », autre envoi) : ses événements seraient tous ignorés, et le
    // message suivant la reprendrait sans jamais recevoir de réponse. Elle est fermée.
    if (generations.get(conversation.id) !== generation) {
      void session.close().catch(() => undefined);
      throw new Error(messages().agent.store.sendStopped);
    }
    sessions.set(conversation.id, { session, signature: wanted });
    // Une session neuve vient de recevoir la règle du jour ; une session reprise garde ce qu’elle savait.
    if (opened.fresh) knownTeam.set(conversation.id, opened.team);
    const t = messages().agent.store;
    if (refused !== undefined) {
      // L’ancienne session n’est oubliée qu’une fois la neuve ouverte ; un harnais a pu déjà donner le nouvel identifiant.
      const old = conversation.sessionId;
      patchConversation(conversation.id, (latest) =>
        latest.sessionId === old ? { ...latest, sessionId: undefined } : latest,
      );
      addNotice(
        conversation.id,
        currentTurnId,
        t.resumeFailedTitle,
        t.resumeFailed(PROVIDER_LABEL[conversation.provider], refused),
      );
    }
    if (shortened) addNotice(conversation.id, currentTurnId, t.historyShortenedTitle, t.historyShortened);
    return session;
  };

  /**
   * Photo de départ d’un tour, prise par le cœur (`turn_photos.rs`, comme T3 Code) : la photo de fin du tour précédent
   * de la conversation, sinon une photo neuve. Elle a 5 s ; au-delà, le message part et le tour dit qu’il ne pourra pas
   * être annulé. Après un arrêt, elle attend que la photo de fin du tour arrêté soit demandée.
   */
  const startBaseline = async (
    id: string,
    turnId: string,
    previous: string | undefined,
  ): Promise<Pick<Turn, "snapshot" | "undoUnavailable">> => {
    const t = messages().agent.store;
    await closings.get(id);
    try {
      const result = await invoke<{
        tree: string | null;
        reason?: string;
        slow?: "timeout" | "skipped";
        waitedMs?: number;
      }>("space.turnStart", { conversation: id, previous });
      if (typeof result?.waitedMs === "number") recordMonitorEvent("agentSend", result.waitedMs, "previousTurn");
      if (result?.tree) return { snapshot: { before: result.tree } };
      if (result?.slow) {
        photoless.add(turnId);
        return { undoUnavailable: t.cannotUndoLater(result.slow === "skipped" ? t.photosSkipped : t.photoTooSlow) };
      }
      return { undoUnavailable: result?.reason };
    } catch (error) {
      return { undoUnavailable: t.cannotUndoLater(message(error)) };
    }
  };

  /** Commence un tour : le message rejoint le fil et part dans la session de la conversation. */
  /**
   * Session neuve dans le fil (AP-15) : la session vivante se ferme en arrière-plan, le fil garde un repère, et le
   * relevé de la session fermée part dans le carnet de l’agent (sauf si l’agent l’a résumée lui-même). Rien de tout cela
   * ne retient le message.
   */
  const rotate = (
    id: string,
    before: Conversation,
    turnId: string,
    rotation: { reason: SessionReason; topic?: string },
  ) => {
    const live = sessions.get(id);
    sessions.delete(id);
    resuming.delete(id);
    // Les derniers événements de l’ancienne session (son « closed ») ne finissent pas le tour qui commence.
    if (live) {
      nextGeneration(id);
      void shut(live);
    }
    rotations.set(id, rotation);
    const closed = sessionTurns(before);
    const now = Date.now();
    patchConversation(id, (latest) => ({
      ...latest,
      sessionId: undefined,
      freshStart: undefined,
      session: {
        turn: turnId,
        startedAt: now,
        reason: rotation.reason,
        ...(rotation.topic ? { topic: rotation.topic } : {}),
      },
    }));
    const t = messages().agent.thread;
    const last = lastExchange(before);
    const when =
      last === undefined
        ? undefined
        : new Date(last).toLocaleString(intlLocale(), {
            day: "numeric",
            month: "short",
            hour: "2-digit",
            minute: "2-digit",
          });
    addNotice(id, turnId, t.newSession, t.newSessionDetail(rotation.reason, rotation.topic, when));
    if (rotation.reason === "fresh" && before.freshStart?.summarized) return;
    const digest = sessionDigest(closed);
    if (!digest) return;
    void invoke("roster.session.close", {
      conversation: id,
      reason: rotation.topic ?? t.closedReason(rotation.reason),
      digest,
    }).catch((error: unknown) => console.warn("Relevé de session non écrit dans le carnet :", error));
  };

  /** Le fil d’un agent suit sa fiche (AP-135). Un tour en cours finit sur la session déjà ouverte. */
  const applyCard = (id: string) => {
    const conversation = current(id);
    const card = conversation && cardOfThread(conversation);
    if (!conversation || !card) return;
    const next = followedCard(conversation, card, () => usableProvider(get().defaults.provider));
    if (next) get().update(id, next);
  };

  const startTurn = async (id: string, userMessage: UserMessage, turnId = newId(), retryOf?: string) => {
    const conversation = current(id);
    if (!conversation) return;
    // Fil d’un agent (AP-15) : session périmée, trop longue, ou sujet nouveau demandé par l’agent. Une relance garde
    // la session de son tour.
    const rotation = retryOf ? null : sessionRotation(conversation, Date.now(), sessionHours());
    const previousTurn = conversation.turns.at(-1)?.id;
    const first = conversation.turns.length === 0;
    const turn: Turn = {
      id: turnId,
      user: userMessage,
      items: [],
      status: "running",
      delivery: "sending",
      startedAt: Date.now(),
      ...(retryOf ? { retryOf } : {}),
    };
    itemTurns.set(id, new Map());
    patchConversation(id, (latest) => {
      // Un agent se nomme par son nom et son action (`agentLabel.ts`) : aucun titre tiré d’un message, ni d’un modèle.
      const titled = first && !isAgentConversation(latest);
      const title = titled && isNewConversationTitle(latest.title) ? conversationTitle(userMessage.text) : latest.title;
      const siblings = get()
        .headers.filter((header) => header.id !== id && header.started)
        .map((header) => header.title);
      return {
        ...latest,
        title,
        // Un titre générique, tronqué ou en double est confié au modèle de nommage, comme dans OneApp.
        ...(titled && !latest.forkedFrom && needsAutoTitle(title, siblings) ? { autoTitle: true } : {}),
        turns: [...latest.turns, turn],
        started: true,
        updatedAt: Date.now(),
        pendingQuestion: undefined,
      };
    });
    if (rotation) rotate(id, conversation, turn.id, rotation);
    const live = sessions.get(id);
    const launching = live?.signature !== signature(current(id) ?? conversation);
    // Seule la même session de Claude Code peut encore finir le tour d’avant : son accusé départage les deux.
    if (launching || conversation.provider !== "claude") unended.delete(id);
    else if (unended.has(id)) {
      doubtful.add(turn.id);
      if (!UUID.test(turn.id)) unended.delete(id);
    }
    patchRuntime(id, (runtime) => ({ ...runtime, status: "connecting", launching, planLive: false }));
    lastEventAt.set(id, Date.now());
    silenceWatch.start();
    // Le message a quitté la file : c’est écrit avant qu’il parte. Une fenêtre rechargée relirait sinon l’ancienne
    // file et l’enverrait une seconde fois. L’écriture locale se fait pendant l’ouverture de la session ; refusée, elle
    // est dite (`saveError`) et le message part quand même.
    const recorded = save(id);
    // La session s’ouvre (ou reprend) pendant la photo de l’espace : lancer un harnais prend plusieurs secondes, et
    // le message ne part qu’après la photo, avant que l’agent puisse écrire.
    const opening = ensureSession(current(id) ?? conversation, turn.id);
    opening.catch(() => undefined);
    timeStep("session", opening);
    // Photo de l’espace avant que l’agent n’écrive : c’est ce qui rend le tour annulable, sans commit. C’est la photo
    // de fin du tour précédent quand elle existe, et elle a un budget : le message ne l’attend jamais plus de 5 s.
    const baseline = timeStep("baseline", startBaseline(id, turn.id, previousTurn));
    const start = await baseline;
    if (current(id)?.turns.at(-1)?.id === turn.id) patchTurn(id, (latest) => ({ ...latest, ...start }));
    launches.add(turn.id);
    try {
      const session = await opening;
      await recorded;
      // Arrêté pendant l’ouverture : le message ne part pas.
      if (current(id)?.turns.at(-1)?.id !== turn.id || current(id)?.turns.at(-1)?.status !== "running") return;
      await timeStep("send", session.send(withTeam(id, userMessage), userMessage.attachments, turn.id));
    } catch (error) {
      if (current(id)?.turns.at(-1)?.id !== turn.id || current(id)?.turns.at(-1)?.status !== "running") return;
      failDelivery(id, turn.id, error);
      await finishTurn(id, "error");
    } finally {
      launches.delete(turn.id);
    }
  };

  /** AP-185 : un tour dont le lancement n’a pas répondu n’est plus « en cours ». */
  const failUnstarted = (id: string) => {
    const turnId = current(id)?.turns.at(-1)?.id;
    if (!turnId) return;
    launches.delete(turnId);
    failDelivery(id, turnId, new Error(messages().agent.store.notStarted));
    patchTurn(id, (turn) => ({ ...turn, notStarted: true }));
    void finishTurn(id, "error");
  };

  /** Espace dont les conversations sont en mémoire ; `undefined` avant le premier chargement. */
  let loadedSpace: string | null | undefined;
  let loading: { space: string | null; promise: Promise<void> } | undefined;
  /**
   * Ferme les CLI de toutes les conversations (fermeture de la fenêtre, passage à un autre espace). Un suivi perdu ainsi
   * relance son agent à la réouverture, pas pendant qu’on quitte.
   */
  const closeAllSessions = () => Promise.all([...sessions.keys()].map((id) => dropSession(id, "later")));

  /** Tâches de fond, lancées au premier chargement : libération des CLI au repos, nommage, fermeture de la fenêtre. */
  const startBackground = () => {
    if (backgroundStarted) return;
    backgroundStarted = true;
    // Une conversation qui a fini depuis longtemps libère son CLI ; son prochain message rouvre une session.
    setInterval(() => {
      nextMinute();
      void releaseIdleSessions(IDLE_SESSION_MS).catch(() => undefined);
      if (isSecondaryWindow() || Date.now() < nextTidy) return;
      nextTidy = Date.now() + TIDY_EVERY_MS;
      void tidyThreads().catch((error: unknown) => console.warn("Fils non rangés :", error));
    }, MINUTE_MS);
    // Péremption des sessions du fil (AP-15) : lue une fois, sans retenir le démarrage.
    if (useAgentPreferences.getState().status === "idle") void useAgentPreferences.getState().load();
    // Les fils des agents suivent leur fiche dès qu’elle est relue, page Agent ouverte ou non (AP-135).
    if (!isSecondaryWindow()) {
      const follow = () => {
        for (const card of rosterStore.useStore.getState().data?.agents ?? [])
          if (!card.builtIn)
            void get()
              .followCard(card.id)
              .catch(() => undefined);
      };
      rosterStore.useStore.subscribe((state, previous) => {
        if (state.updatedAt !== previous.updatedAt) follow();
      });
      follow();
    }
    onNativeEvent("roster:changed", (payload) => {
      const { agent, harness } = (payload ?? {}) as { agent?: string; harness?: boolean };
      if (agent && harness) cardChanges.set(agent, (cardChanges.get(agent) ?? 0) + 1);
      // La liste est relue même sans écran qui la montre : le fil de l’agent suit sa fiche (AP-135).
      if (!isSecondaryWindow()) rosterStore.outdate();
    });
    // `fresh_start` (AP-15) : l’agent veut une session neuve ; seule la fenêtre qui fait tourner sa session la note.
    onNativeEvent("agent:fresh-start", (payload) => {
      const { conversation, reason, summarized } = payload as {
        conversation: string;
        reason: string;
        summarized?: boolean;
      };
      if (!sessions.has(conversation) || !current(conversation)?.thread) return;
      patchConversation(conversation, (latest) => ({
        ...latest,
        freshStart: { reason, at: Date.now(), ...(summarized ? { summarized: true } : {}) },
      }));
    });
    // Seule la fenêtre principale relance les suivis et lance les délégués : deux fenêtres relanceraient deux fois. Une
    // fenêtre secondaire est un miroir (`agentsWindow.ts`), et ne passe pas ici.
    if (!isSecondaryWindow()) {
      // Résultats que les agents passent à Alfred : il les connaît même si son fil n’a jamais été ouvert (AP-56).
      tracesStore.retain();
      // Délégation : les tâches prêtes des coordinatrices partent dans leurs propres conversations.
      void import("./delegation").then(({ bindDelegation }) => bindDelegation());
      // Entre agents (AP-8) : les questions et informations partent dans la conversation de l’agent visé.
      void import("../roster/lateral").then(({ bindLateral }) => bindLateral());
    }
    watchConversationTitles(
      {
        candidates: () =>
          Object.values(get().loaded)
            .filter((conversation) => conversation.autoTitle && !isAgentConversation(conversation))
            .map((conversation) => ({ id: conversation.id, firstMessage: conversation.turns[0]?.user.text })),
        stillWanted: (id) => Boolean(current(id)?.autoTitle),
        setTitle: async (id, title) => {
          const next = cleanConversationTitle(title);
          if (!next) return;
          patchConversation(id, (conversation) => ({ ...conversation, title: next, autoTitle: undefined }));
          await save(id);
        },
        model: () => titlingModel(get().defaults, get().titling),
        subscribe: (listener) => useAgents.subscribe(listener),
      },
      async (prompt, model, timeoutMs) => (await import("./oneShot")).complete(prompt, model, timeoutMs),
    );
    void bindMainWindowClose({ save: () => get().flush(), stopSessions: closeAllSessions }).catch(() => undefined);
  };

  /**
   * Ferme le CLI des conversations au repos depuis `idleMs` ; leur prochain message rouvre une session. Une
   * conversation au travail, qui attend une réponse, dont la file n’est pas vide ou dont un sous-agent travaille garde la sienne.
   */
  const releaseIdleSessions = async (idleMs: number, now = Date.now()) => {
    const idle = [...sessions.keys()].filter((id) => {
      const conversation = current(id);
      const runtime = get().runtime[id] ?? idleRuntime;
      return (
        conversation &&
        runtime.status === "idle" &&
        !runtime.approvals.length &&
        !runtime.questions.length &&
        !runtime.queued.length &&
        !hasRunningWork(runtime) &&
        conversation.turns.at(-1)?.status !== "running" &&
        now - conversation.updatedAt >= idleMs
      );
    });
    await Promise.all(idle.map((id) => dropSession(id)));
    return idle.length;
  };

  /** Un tour, une question, un message en attente ou un travail de fond : le fil ne se range pas maintenant (AP-122). */
  const isBusy = (thread: ConversationHeader): boolean => {
    const { headers, runtime } = get();
    const works = (id: string) => {
      const state = runtime[id];
      return (
        state !== undefined &&
        (state.status !== "idle" ||
          state.approvals.length + state.questions.length + state.queued.length > 0 ||
          hasRunningWork(state))
      );
    };
    return (
      Boolean(thread.pendingQuestion) ||
      current(thread.id)?.turns.at(-1)?.status === "running" ||
      works(thread.id) ||
      backgroundWorkOf(headers, thread.agent ?? ALFRED_AGENT).some(({ id }) => works(id))
    );
  };

  /** Retire de la mémoire les échanges rangés d’un fil que personne ne regarde, ici ou ailleurs : l’écran ne bouge pas. */
  const dropMoved = (id: string) => {
    if (!movedTurns.has(id) || !get().loaded[id] || mirrors > 0 || isViewed(id)) return;
    flushStream();
    const conversation = current(id);
    if (conversation) commit([withoutMoved(conversation)]);
    movedTurns.delete(id);
  };

  /**
   * Range les vieux échanges des fils dans leurs archives (AP-122), en arrière-plan : le cœur choisit et écrit, d’un
   * seul coup. Un fil occupé attend le passage suivant ; un service lent ou en panne ne change rien à l’écran.
   */
  const tidyThreads = async () => {
    const space = loadedSpace;
    if (!get().ready || get().loadError) return;
    for (const id of [...movedTurns.keys()]) dropMoved(id);
    const threads = get().headers.filter((header) => header.thread && !header.archived);
    // Le cœur découpe ce qui est enregistré : une écriture en attente part d’abord.
    await Promise.all(threads.filter(({ id }) => saveTimers.has(id)).map(({ id }) => save(id)));
    const answer = await invoke<{ moved?: ArchivedPart[] } | null>("conversations.tidy", {
      busy: threads.filter(isBusy).map(({ id }) => id),
    });
    if (loadedSpace !== space) return;
    for (const { id, turns, archivedUntil, archives } of answer?.moved ?? []) {
      movedTurns.set(id, new Set([...(movedTurns.get(id) ?? []), ...turns]));
      const added = validateHeaders(archives);
      const ids = new Set(added.map((header) => header.id));
      set((state) => ({ headers: [...state.headers.filter((header) => !ids.has(header.id)), ...added] }));
      // Réenregistré ensuite : un message arrivé pendant le rangement a pu écrire le fil d’avant.
      if (current(id)) patchConversation(id, (conversation) => ({ ...conversation, archivedUntil }));
      else
        set((state) => ({
          headers: state.headers.map((header) => (header.id === id ? { ...header, archivedUntil } : header)),
        }));
      dropMoved(id);
    }
  };

  /** Lit les conversations et les choix par défaut de l’espace `spacePath`, et les affiche. */
  const loadSpace = async (spacePath: string | null) => {
    let headers: ConversationHeader[];
    let defaults: AgentDefaults | null;
    let titling: TitlingModel | null;
    try {
      const [list, saved] = await Promise.all([
        invoke<unknown>("conversations.list"),
        invoke<Record<string, unknown> | null>("settings.getMany", { keys: ["agents.defaults", "agents.titling"] }),
      ]);
      // La file enregistrée revient à la session vivante à l’ouverture de la conversation, pas dans la liste.
      headers = validateHeaders(list).map(
        ({ queued: _queued, ...header }: ConversationHeader & { queued?: unknown }) => header,
      );
      defaults = (saved?.["agents.defaults"] as AgentDefaults | null | undefined) ?? null;
      titling = (saved?.["agents.titling"] as TitlingModel | null | undefined) ?? null;
    } catch {
      if (loadedSpace === spacePath) set({ loadError: loadError() });
      return;
    }
    // Un autre espace a été ouvert pendant la lecture : sa liste ne s’affiche pas par-dessus.
    if (loadedSpace !== spacePath) return;
    const showing = useShell.getState().view.kind === "agent" && !get().activeId;
    let selected: string | undefined;
    let adopted = false;
    set((state) => {
      // Une conversation déjà chargée garde son état vivant ; un tour resté « en cours » sur le disque est arrêté.
      const known = new Set(headers.map((header) => header.id));
      const unsaved = Object.values(state.loaded)
        .filter((conversation) => !known.has(conversation.id))
        .map(withoutTurns);
      const merged = [
        ...unsaved,
        ...headers.map((header) => {
          const live = state.loaded[header.id];
          if (live) return withoutTurns(live);
          return header.lastStatus === "running" ? { ...header, lastStatus: "cancelled" as const } : header;
        }),
      ];
      // La conversation ouverte est retenue pour la session, sinon c’est la plus récente, comme dans OneApp.
      if (showing) {
        // Le fil de l’agent qui était affiché (AP-15, AP-17), Alfred par défaut : jamais une conversation de son
        // historique (ancien échange, page, tâche), même retenue. Sans fil ni conversation à adopter, aucune n’est
        // choisie ici : la page crée le fil d’Alfred (`ensureThread`).
        const remembered = merged.find((header) => header.id === rememberedSelected() && !header.archived);
        const shown = threadOf(merged, remembered?.agent ?? ALFRED_AGENT);
        const { thread, adopt } = shown.thread || shown.adopt ? shown : threadOf(merged, ALFRED_AGENT);
        adopted = !thread && !!adopt;
        selected = thread?.id ?? adopt?.id;
      }
      return {
        headers: merged,
        defaults: { ...DEFAULTS, ...(defaults ?? {}) },
        titling,
        ready: true,
        loadError: undefined,
        ...(selected ? { activeId: selected } : {}),
      };
    });
    startBackground();
    // Suivis : une conversation qui attendait un événement de module est relancée quand il arrive ; à chaque espace
    // ouvert, les suivis perdus avec leur session relancent aussi leur agent (AP-151).
    if (!isSecondaryWindow()) void import("./watches").then(({ bindAgentWatches }) => bindAgentWatches());
    if (selected) await get().open(selected);
    // L’adoption n’écrit que dans la fenêtre principale : une fenêtre détachée ne marque pas le fil en même temps.
    if (selected && adopted && !isSecondaryWindow() && get().loaded[selected] && !get().loaded[selected]?.thread)
      get().update(selected, { thread: true });
  };

  engine = {
    flushStream,
    poke,
    tidyThreads,
    releaseIdleSessions,
    checkSilence: () => silenceWatch.check(),
    isViewed,
    announce,
    reset: () => {
      userStopped.clear();
      itemTurns.clear();
      steering.clear();
      earlyDeliveries.clear();
      heldIdle.clear();
      awaited.clear();
      heldEnds.clear();
      unended.clear();
      revived.clear();
      doubtful.clear();
      pendingStream.clear();
      shownAt.clear();
      movedTurns.clear();
      clearTimeout(streamTimer);
      streamTimer = undefined;
      silenceWatch.stop();
      loading = undefined;
    },
  };

  return {
    headers: [],
    loaded: {},
    runtime: {},
    activeId: null,
    defaults: DEFAULTS,
    ready: false,
    follow: {},

    async load() {
      // Un autre espace ouvert : ses conversations remplacent celles de l’espace quitté, sans rien en garder.
      const spacePath = useShell.getState().snapshot?.path ?? null;
      if (loadedSpace !== undefined && loadedSpace !== spacePath) {
        flushStream();
        // Les CLI se ferment en arrière-plan : les conversations du nouvel espace ne les attendent pas.
        void closeAllSessions();
        rememberSelected(null);
        movedTurns.clear();
        nextTidy = 0;
        set({ headers: [], loaded: {}, runtime: {}, activeId: null, follow: {}, ready: false });
      }
      loadedSpace = spacePath;
      // Deux écrans qui chargent le même espace en même temps partagent la lecture.
      if (loading?.space === spacePath) return loading.promise;
      const promise = loadSpace(spacePath).finally(() => {
        if (loading?.promise === promise) loading = undefined;
      });
      loading = { space: spacePath, promise };
      return promise;
    },

    retryLoad() {
      return get().load();
    },

    async retrySave() {
      await get()
        .flush()
        .catch(() => undefined);
    },

    async persist(id) {
      flushStream();
      return save(id);
    },

    async flush() {
      flushStream();
      const ids = new Set([...saveTimers.keys(), ...failedSaves]);
      await Promise.all([...ids].map((id) => save(id)));
      const { saveError } = get();
      if (saveError) throw new Error(saveError);
    },

    async setDefaults(defaults) {
      set({ defaults });
      await invoke("settings.set", { key: "agents.defaults", value: defaults });
    },

    async open(id) {
      const left = get().activeId;
      set({ activeId: id });
      if (left && left !== id) dropMoved(left);
      rememberSelected(id);
      if (!id) return;
      await get().ensureLoaded(id);
      if (current(id)?.unread) patchConversation(id, (conversation) => ({ ...conversation, unread: false }));
    },

    async show(id) {
      useShell.getState().setView({ kind: "agent" });
      // Un travail de fond se lit dans le fil de son agent (AP-48).
      await get().open(threadShowing(get().headers, id) ?? id);
    },

    async ensureLoaded(id) {
      if (current(id)) return;
      let conversation: Conversation;
      let works: { tasks?: readonly AgentTask[]; error?: string };
      try {
        const saved = await invoke<unknown>("conversations.get", { id });
        if (saved === null || saved === undefined) return;
        // Les travaux gardés accompagnent la lecture ; ils ne font pas partie de la conversation.
        const { savedTasks, savedTasksError, ...data } = saved as Record<string, unknown>;
        works = { tasks: savedTasks as AgentTask[] | undefined, error: savedTasksError as string | undefined };
        conversation = validateConversation(data);
      } catch (error) {
        set({ loadError: error instanceof InvalidConversationError ? error.message : loadError() });
        return;
      }
      if (current(id)) return;
      // Un tour resté « en cours » vient d’une fermeture d’Alfred au milieu d’une réponse.
      const turns = conversation.turns.map((turn) =>
        turn.status === "running"
          ? {
              ...turn,
              status: "cancelled" as const,
              endedAt: turn.endedAt ?? Date.now(),
              error: turn.error ?? messages().agent.store.interruptedAtClose,
            }
          : turn,
      );
      if (works.tasks?.length) restoreTasks(id, works.tasks);
      if (works.error) tasksUnread(id, works.error);
      const { queued, ...saved } = conversation;
      const restored = { ...saved, turns, lastStatus: turns.at(-1)?.status };
      set((state) => {
        const runtime = state.runtime[id] ?? idleRuntime;
        return {
          loaded: { ...state.loaded, [id]: restored },
          headers: state.headers.map((header) => (header.id === id ? withoutTurns(restored) : header)),
          // La file d’avant la fermeture est rendue, comme dans OneApp ; elle attend l’utilisateur.
          ...(queued?.length && !runtime.queued.length
            ? { runtime: { ...state.runtime, [id]: { ...runtime, queued } } }
            : {}),
        };
      });
    },

    create(options = {}) {
      const { defaults } = get();
      // Le harnais par défaut n’est peut-être pas installé ici : le premier installé le remplace.
      const provider = options.provider ?? usableProvider(defaults.provider);
      const preset = defaults.models[provider] ?? {};
      const now = Date.now();
      const conversation: Conversation = {
        id: options.id ?? newId(),
        title: (options.title && cleanConversationTitle(options.title)) || newConversationTitle(),
        provider,
        model: options.model ?? preset.model,
        effort: options.effort ?? preset.effort,
        cwd: options.cwd ?? useShell.getState().snapshot?.path ?? "",
        autonomy: options.autonomy ?? defaults.autonomy,
        createdAt: now,
        updatedAt: now,
        archived: false,
        unread: false,
        started: false,
        ...(options.origin ? { origin: options.origin } : {}),
        ...(options.module ? { module: options.module } : {}),
        ...(options.agent && options.agent !== ALFRED_AGENT ? { agent: options.agent } : {}),
        ...(options.thread ? { thread: true } : {}),
        ...(options.card ? { card: options.card } : {}),
        turns: [],
      };
      set((state) => ({
        loaded: { ...state.loaded, [conversation.id]: conversation },
        headers: [withoutTurns(conversation), ...state.headers],
      }));
      return conversation;
    },

    update(id, patch) {
      // Comme OneApp, seule une session du même harnais se reprend : un autre harnais repart de l’historique.
      patchConversation(id, (conversation) => ({
        ...conversation,
        ...patch,
        ...(patch.provider && patch.provider !== conversation.provider ? { sessionId: undefined } : {}),
      }));
    },

    async followCard(agent) {
      // Sans fil, ou sans fiche modifiable : rien à lire.
      if (agent === ALFRED_AGENT || agent === BUILDER_AGENT || !threadOf(get().headers, agent).thread) return;
      await rosterStore.pending(CARD_WAIT_MS);
      const thread = threadOf(get().headers, agent).thread;
      const card = thread && cardOfThread(thread);
      if (!thread || !card || !followedCard(thread, card, () => thread.provider)) return;
      await get().ensureLoaded(thread.id);
      applyCard(thread.id);
    },

    async rename(id, title) {
      const next = cleanConversationTitle(title);
      if (!next) return;
      await get().ensureLoaded(id);
      // Un renommage manuel l’emporte sur le nommage automatique, même en cours.
      patchConversation(id, (conversation) => ({ ...conversation, title: next, autoTitle: undefined }));
      await save(id);
    },

    async archive(id) {
      await get().ensureLoaded(id);
      // Archivée, elle n’attend plus rien : ses suivis sont arrêtés, et une coordinatrice arrête ses délégués.
      void invoke("agents.watches.cancelConversation", { conversation: id }).catch(() => undefined);
      if (current(id)?.coordinator) void import("./delegation").then(({ stopDelegates }) => stopDelegates(id));
      const busy = (get().runtime[id]?.status ?? "idle") !== "idle" || current(id)?.turns.at(-1)?.status === "running";
      // Comme OneApp, elle est masquée avant l’arrêt : un tour arrêté par l’archivage n’est pas annoncé. Archivée,
      // elle n’est plus « à consulter » ; sa file reste, figée, et une session au repos libère son CLI.
      patchConversation(id, (conversation) => ({
        ...conversation,
        archived: true,
        archivedAt: Date.now(),
        unread: false,
      }));
      if (busy) await get().cancel(id);
      void dropSession(id, "drop");
      if (get().activeId === id) {
        set({ activeId: null });
        rememberSelected(null);
      }
      await save(id);
    },

    async unarchive(id) {
      await get().ensureLoaded(id);
      // Rendue visible sans être signalée « à consulter », comme dans OneApp.
      patchConversation(id, ({ archivedAt: _archivedAt, ...conversation }) => ({
        ...conversation,
        archived: false,
        unread: false,
      }));
      await save(id);
    },

    async markUnread(id) {
      await get().ensureLoaded(id);
      patchConversation(id, (conversation) => ({ ...conversation, unread: true }));
      await save(id);
      // La conversation ouverte se lirait aussitôt : la page Agent passe à une autre, ou à un brouillon.
      if (get().activeId === id) {
        const other = listedConversations(get().headers).find((header) => header.id !== id && !header.archive);
        await get().open(other?.id ?? get().create().id);
      }
    },

    async send(id, input, options) {
      const conversation = current(id);
      if (!conversation) return;
      const prepared = preparedMessage(input);
      const runtime = get().runtime[id] ?? idleRuntime;
      const messageId = options?.messageId;
      if (
        messageId &&
        (conversation.turns.some((turn) => turn.id === messageId) ||
          runtime.queued.some((item) => item.id === messageId))
      )
        return;
      if (runtime.queued.length >= MAX_QUEUED_MESSAGES)
        throw new Error(messages().agent.store.queueFull(MAX_QUEUED_MESSAGES));
      const busy = runtime.status !== "idle" || conversation.turns.at(-1)?.status === "running";
      // Le relevé se recolle en bas pour montrer le message envoyé.
      set((state) => ({ follow: { ...state.follow, [id]: (state.follow[id] ?? 0) + 1 } }));
      // Les mots de l’utilisateur (`now`) partent tout de suite, jamais derrière la file, et ne coupent jamais un travail.
      const pending = runtime.queued.some((item) => item.immediate);
      if (!busy && !pending && (options?.now || !runtime.queued.length)) {
        await startTurn(id, prepared, messageId);
        return;
      }
      const queuedId = messageId ?? newId();
      if (options?.now && !options.keepReply) {
        // Il ne se montre pas dans la file : « en cours d’envoi » dès maintenant, en pointillés dans le relevé.
        setQueue(id, (queued) => ahead(queued, { id: queuedId, message: prepared, sending: true, immediate: true }));
        try {
          await inTurn(id, () => pump(id));
        } catch (error) {
          // L’envoi a échoué : le message quitte la file, la saisie le reprend.
          setQueue(id, (queued) => queued.filter((item) => item.id !== queuedId));
          throw error;
        }
        return;
      }
      setQueue(id, (queued) => [...queued, { id: queuedId, message: prepared }]);
      if (busy) {
        if (options?.now) await get().sendQueuedNow(id, queuedId, { keepReply: true });
        return;
      }
      if (pending) return;
      // Comme OneApp, une file restée en attente (après une erreur ou un arrêt) part dans l’ordre : le message le plus
      // ancien d’abord, celui-ci à son tour.
      const next = get().runtime[id]?.queued.find((item) => !item.sending);
      if (!next) return;
      setQueue(id, (queued) => queued.filter((item) => item.id !== next.id));
      await startTurn(id, next.message, next.id);
    },

    async record(id, messageId, text, done) {
      const now = Date.now();
      patchConversation(id, (latest) => {
        if (latest.turns.some((turn) => turn.id === messageId)) return latest;
        const turn: Turn = {
          id: messageId,
          user: { text, attachments: [], contexts: [] },
          items: [{ kind: "message", id: `${messageId}:done`, content: done, occurredAt: now }],
          status: "done",
          startedAt: now,
          endedAt: now,
          untold: true,
        };
        // Une réponse en cours reste la dernière : l’échange se range juste avant.
        const at = latest.turns.at(-1)?.status === "running" ? latest.turns.length - 1 : latest.turns.length;
        const turns = [...latest.turns.slice(0, at), turn, ...latest.turns.slice(at)];
        return { ...latest, started: true, turns, updatedAt: now };
      });
      await save(id);
    },

    async retry(id) {
      const conversation = current(id);
      const last = conversation?.turns.at(-1);
      if (!last || (last.status !== "error" && last.status !== "cancelled")) return;
      if ((get().runtime[id]?.status ?? "idle") !== "idle") return;
      // Comme OneApp : le message du tour repart en tête, avant la file, dans un nouveau tour qui lui est rattaché.
      set((state) => ({ follow: { ...state.follow, [id]: (state.follow[id] ?? 0) + 1 } }));
      await startTurn(id, structuredClone(last.user), newId(), last.retryOf ?? last.id);
    },

    async resend(id, turnId) {
      const turn = current(id)?.turns.find((candidate) => candidate.id === turnId);
      if (!turn) throw new Error(messages().agent.store.messageGone);
      await get().send(id, structuredClone(turn.user), { now: true });
    },

    async fork(id, turnId, from = "reply") {
      await get().ensureLoaded(id);
      const source = current(id);
      const index = source?.turns.findIndex((turn) => turn.id === turnId) ?? -1;
      if (!source || index < 0) throw new Error(messages().agent.store.messageGone);
      const history = structuredClone(source.turns.slice(0, from === "user" ? index : index + 1)).map((turn) =>
        turn.status === "running" ? { ...turn, status: "cancelled" as const, endedAt: Date.now() } : turn,
      );
      const origin = currentLabel(source, get().headers);
      const created = get().create({
        provider: source.provider,
        model: source.model,
        effort: source.effort,
        cwd: source.cwd,
        autonomy: source.autonomy,
        title: messages().agent.store.forkTitle(origin),
        ...(source.origin ? { origin: source.origin } : {}),
      });
      // Comme OneApp, un titre déjà porté (deuxième reprise du même fil) est confié au modèle de nommage.
      const siblings = get()
        .headers.filter((header) => header.id !== created.id && header.started)
        .map((header) => header.title);
      // La session du harnais d’origine n’est pas copiée : la première session reçoit cet historique.
      patchConversation(created.id, (conversation) => ({
        ...conversation,
        turns: history,
        started: true,
        forkedFrom: { id: source.id, title: origin },
        ...(needsAutoTitle(conversation.title, siblings) ? { autoTitle: true } : {}),
      }));
      if (source.origin?.agent) {
        // La reprise garde l’agent de la page ; sans lui, elle ne doit pas exister.
        try {
          await invoke("agentPages.inherit", { from: source.id, to: created.id });
        } catch (error) {
          await get().remove(created.id);
          throw error;
        }
      }
      await save(created.id);
      // Depuis une page agent, la reprise s’affiche dans cette page ; ailleurs, dans la page Agent.
      if (source.origin?.agent)
        useShell.getState().showPageConversation(source.origin.reference, created.id, source.id);
      if (!source.origin?.agent || useShell.getState().view.kind === "agent") await get().open(created.id);
      notify({
        title: newConversationTitle(),
        description: messages().agent.store.forkDescription(origin),
        tone: "success",
      });
      return { id: created.id, ...(from === "user" ? { draft: structuredClone(source.turns[index].user) } : {}) };
    },

    reorderQueued(id, queuedIds) {
      const queue = get().runtime[id]?.queued ?? [];
      const byId = new Map(queue.map((item) => [item.id, item]));
      const ordered = queuedIds.flatMap((queuedId) => byId.get(queuedId) ?? []);
      if (ordered.length !== queue.length || new Set(ordered).size !== queue.length) return;
      setQueue(id, () => ordered);
    },

    moveQueued(id, queuedId, offset) {
      const queue = [...(get().runtime[id]?.queued ?? [])];
      const index = queue.findIndex((item) => item.id === queuedId);
      if (index < 0 || index + offset < 0 || index + offset >= queue.length) return;
      [queue[index], queue[index + offset]] = [queue[index + offset], queue[index]];
      setQueue(id, () => queue);
    },

    sendQueuedNow(id, queuedId, options) {
      // Une précision qui garde la réponse essaie une fois ; sinon elle reste un message ordinaire de la file.
      if (options?.keepReply) return inTurn(id, () => deliverNow(id, queuedId));
      setQueue(id, (queued) => {
        const found = queued.find((item) => item.id === queuedId);
        if (!found || found.immediate) return queued;
        const rest = queued.filter((item) => item !== found);
        return ahead(rest, { ...found, sending: true, immediate: true });
      });
      return inTurn(id, () => pump(id));
    },

    editQueued(id, queuedId, text) {
      if (!text.trim()) throw new Error(messages().agent.store.typeMessage);
      setQueue(id, (queued) =>
        queued.map((item) =>
          item.id === queuedId && !item.sending ? { ...item, message: { ...item.message, text } } : item,
        ),
      );
    },

    unqueue(id, queuedId) {
      const found = get().runtime[id]?.queued.find((item) => item.id === queuedId);
      if (found) setQueue(id, (queued) => queued.filter((item) => item.id !== queuedId));
      return found?.message;
    },

    async cancel(id, options) {
      // Le tour est arrêté tout de suite à l’écran, sans attendre la confirmation du CLI.
      const turn = current(id)?.turns.at(-1);
      const running = turn?.status === "running";
      // Les questions que la réponse arrêtée a posées dans la pastille n’attendent plus.
      if (running)
        void invoke("pill.withdraw", { conversation: id, since: turn.startedAt }).catch((error: unknown) =>
          console.warn("Questions de la réponse arrêtée non retirées :", error),
        );
      interruptSession(id, options?.tasks ?? "drop");
      if (running) await finishTurn(id, "cancelled");
    },

    async stop(id) {
      // Seul un fil parle : arrêter un worker ne coupe pas la phrase d’Alfred.
      if (current(id)?.thread)
        void hush().catch((error: unknown) => console.warn("Voix non coupée à l’arrêt de l’agent :", error));
      const [, entrusted] = await Promise.allSettled([
        get().cancel(id),
        import("./delegation").then(({ stopEntrusted }) => stopEntrusted(id)),
      ]);
      if (entrusted.status === "rejected") throw entrusted.reason;
    },

    async stopTask(id, taskId) {
      const session = sessions.get(id)?.session;
      if (!session?.stopTask) throw new Error(messages().agent.store.cannotStopTask);
      // Arrêtée par l’utilisateur, sa fin ne réveille pas l’agent (AP-151) : marquée avant, l’annonce précède la réponse.
      userStopped.add(`${id}:${taskId}`);
      try {
        await session.stopTask(taskId);
      } catch (error) {
        userStopped.delete(`${id}:${taskId}`);
        throw error;
      }
    },

    loadTasks(id) {
      let pending = taskLoads.get(id);
      if (!pending) {
        pending = invoke<AgentTask[] | null>("agents.taskList", { conversation: id })
          .then((saved) => {
            if (saved?.length) restoreTasks(id, saved);
          })
          .finally(() => taskLoads.delete(id));
        taskLoads.set(id, pending);
      }
      return pending;
    },

    async taskOutput(id, taskId, known) {
      const session = sessions.get(id)?.session;
      if (!session?.taskOutput) throw new Error(messages().agent.store.sessionClosed);
      return session.taskOutput(taskId, known);
    },

    async answerApproval(id, approvalId, optionId) {
      patchRuntime(id, (runtime) => ({
        ...runtime,
        approvals: runtime.approvals.filter((approval) => approval.id !== approvalId),
      }));
      await sessions.get(id)?.session.answer(approvalId, optionId);
      poke(id);
    },

    async answerQuestion(id, requestId, result, error) {
      patchRuntime(id, (runtime) => ({
        ...runtime,
        questions: runtime.questions.filter((question) => question.requestId !== requestId),
      }));
      await invoke("ui.resolve", error ? { requestId, error } : { requestId, result });
      poke(id);
    },

    async remove(id) {
      void invoke("agents.watches.cancelConversation", { conversation: id }).catch(() => undefined);
      patchRuntime(id, (runtime) => ({ ...runtime, queued: [] }));
      await dropSession(id, "drop");
      pendingStream.delete(id);
      shownAt.delete(id);
      clearTimeout(saveTimers.get(id));
      saveTimers.delete(id);
      failedSaves.delete(id);
      await invoke("conversations.delete", { id });
      set((state) => {
        const { [id]: _removed, ...loaded } = state.loaded;
        return {
          loaded,
          headers: state.headers.filter((header) => header.id !== id),
          activeId: state.activeId === id ? null : state.activeId,
        };
      });
    },

    undoTurn(id, turnId) {
      return get().undoTurns(id, [turnId]);
    },

    async undoTurns(id, turnIds) {
      const wanted = new Set(turnIds);
      // Du plus récent au plus ancien : chaque tour se défait sur l’état que le suivant a laissé.
      const commits = (current(id)?.turns ?? []).filter((turn) => wanted.has(turn.id) && undoable(turn)).reverse();
      if (!commits.length) return;
      const undone = new Set<string>();
      const forget = () =>
        patchConversation(id, (conversation) => ({
          ...conversation,
          turns: conversation.turns.map((candidate) =>
            undone.has(candidate.id)
              ? {
                  ...candidate,
                  snapshot: undefined,
                  commit: undefined,
                  changedFiles: undefined,
                  changedLines: undefined,
                }
              : candidate,
          ),
        }));
      try {
        for (const turn of commits) {
          await invoke(
            "space.undoTurn",
            turn.snapshot?.after
              ? { before: turn.snapshot.before, after: turn.snapshot.after }
              : { commit: turn.commit },
          );
          undone.add(turn.id);
        }
      } finally {
        // Un échec en cours de route garde annulés les tours déjà défaits ; les autres restent annulables.
        if (undone.size) forget();
      }
      notify({
        title: messages().agent.store.undone,
        description: messages().agent.store.undoneDescription(commits.length > 1),
        tone: "success",
      });
    },
  };
});

/** Modèle de nommage : celui des réglages, sinon le modèle par défaut. */
function titlingModel(defaults: AgentDefaults, titling: TitlingModel | null | undefined): TitlingModel {
  if (titling?.provider) return titling;
  const provider = usableProvider(defaults.provider);
  return { provider, ...(defaults.models[provider] ?? {}) };
}

/** Annonces retenues pendant une réponse, écrites tout de suite (tests, avant de lire le relevé). */
export function flushAgentUpdates() {
  engine.flushStream();
}

/** Range les vieux échanges des fils (AP-122), fait d’elle-même une minute après l’ouverture, puis toutes les heures. */
export function tidyAgentThreads() {
  return engine.tidyThreads();
}

/** Ferme les CLI au repos depuis `idleMs` (10 min dans l’application) ; rend le nombre de sessions fermées. */
export function releaseIdleAgentSessions(idleMs = IDLE_SESSION_MS, now = Date.now()) {
  return engine.releaseIdleSessions(idleMs, now);
}

/** Passe de la surveillance du silence, faite d’elle-même toutes les 10 s pendant un tour. */
export function checkAgentSilence() {
  engine.checkSilence();
}

/** La conversation est affichée dans cette fenêtre d’Alfred, qu’elle ait le focus ou non. */
export function isViewed(id: string): boolean {
  return engine.isViewed(id);
}

/** Pour les tests : oublie les annonces retenues et arrête la surveillance. */
export function resetAgentEngine() {
  engine.reset();
  announced.clear();
  lastEventAt.clear();
  resuming.clear();
  photoless.clear();
  for (const settle of interrupts.values()) settle(false);
  interrupts.clear();
}

let remoteWait: ((id: string) => Promise<Turn>) | undefined;

/** Fenêtre secondaire : le tour se termine dans la fenêtre principale, qui l’attend pour elle. */
export function forwardTurnWaits(wait: (id: string) => Promise<Turn>) {
  remoteWait = wait;
}

/** Résout quand le tour en cours de la conversation se termine. */
export function waitForTurn(id: string): Promise<Turn> {
  if (remoteWait) return remoteWait(id);
  return new Promise((resolve) => {
    turnWaiters.set(id, [...(turnWaiters.get(id) ?? []), resolve]);
  });
}

let questionsBound = false;

/** Relie les questions posées par les outils d’Alfred (emplacement d’une page) à leur conversation. */
export function bindAgentQuestions() {
  // Une fenêtre secondaire reçoit les questions de la fenêtre principale, seule à les poser et à prévenir.
  if (questionsBound || isSecondaryWindow()) return;
  questionsBound = true;
  onNativeEvent("agent:question", (payload) => {
    const question = payload as {
      requestId: string;
      conversation: string;
      kind: AgentQuestion["kind"];
      payload: Record<string, unknown>;
    };
    const { loaded, headers } = useAgents.getState();
    const asking = loaded[question.conversation];
    const title = asking ? currentLabel(asking, headers) : "Alfred";
    void notifySystem(
      messages().agent.store.awaitsAnswer(title),
      question.kind === "placement" ? messages().agent.store.wherePlacePage : undefined,
    );
    useAgents.setState((state) => {
      const runtime = state.runtime[question.conversation] ?? idleRuntime;
      return {
        runtime: {
          ...state.runtime,
          [question.conversation]: {
            ...runtime,
            questions: [
              ...runtime.questions,
              { requestId: question.requestId, kind: question.kind, payload: question.payload },
            ],
          },
        },
      };
    });
    const { activeId } = useAgents.getState();
    if (activeId !== question.conversation || useShell.getState().view.kind !== "agent") {
      engine.announce("attention", question.conversation, messages().agent.store.choosePlacement);
    }
  });
  // Une question tranchée ailleurs (autre fenêtre, délai dépassé) disparaît de toutes les conversations.
  onNativeEvent("ui:resolved", (payload) => {
    const { requestId } = payload as { requestId: string };
    useAgents.setState((state) => {
      const runtime = Object.fromEntries(
        Object.entries(state.runtime).map(([id, current]) => [
          id,
          current.questions.some((question) => question.requestId === requestId)
            ? { ...current, questions: current.questions.filter((question) => question.requestId !== requestId) }
            : current,
        ]),
      );
      return { runtime };
    });
    for (const id of Object.keys(useAgents.getState().runtime)) engine.poke(id);
  });
}

/** Un tour se défait par ses deux photos, ou par son commit s’il date d’avant les photos. */
export function undoable(turn: Turn): boolean {
  return Boolean(turn.snapshot?.after || turn.commit);
}

/** Étapes de l’envoi d’un message, nommées comme dans OneApp. */
type SendStep = "baseline" | "previousTurn" | "session" | "send";

/**
 * Note dans le moniteur de performance (Ctrl+K, export JSON) la durée d’une étape de l’envoi d’un message, comme
 * OneApp : un événement `agentSend` dont le sujet est l’étape. Rend `work`, inchangé.
 */
function timeStep<T>(step: SendStep, work: Promise<T>): Promise<T> {
  const began = performance.now();
  const done = () => recordMonitorEvent("agentSend", performance.now() - began, step);
  work.then(done, done);
  return work;
}

/**
 * Fin d’un tour : sa photo de fin (le cœur la garde pour le départ du tour suivant), puis les fichiers changés depuis
 * la photo de début, calculés après coup. Un message parti sans attendre cette photo (`late`) a pu y écrire : le tour
 * ne peut plus être annulé.
 */
async function endSnapshot(
  conversation: string,
  turn: string,
  before: string | undefined,
  stopping: Promise<void> | undefined,
): Promise<Partial<Turn>> {
  const t = messages().agent.store;
  const cannot = (reason: string) => ({ snapshot: undefined, undoUnavailable: t.cannotUndo(reason) });
  let after: string;
  try {
    await stopping;
    const result = await invoke<{ tree: string | null; reason?: string; late?: boolean }>("space.turnEnd", {
      conversation,
      turn,
    });
    if (!before) return {};
    if (!result?.tree) return cannot(result?.reason ?? "");
    if (result.late) return cannot(t.photoTooSlow);
    after = result.tree;
  } catch (error) {
    return before ? cannot(message(error)) : {};
  }
  try {
    const result = await invoke<{ files: string[]; lines: (FileLines | null)[] }>("space.turnChanges", {
      before,
      after,
    });
    if (!result.files.length) return { snapshot: undefined };
    return {
      snapshot: { before, after },
      changedFiles: result.files,
      changedLines: Object.fromEntries(
        result.files.flatMap((file, index) => {
          const lines = result.lines[index];
          return lines ? [[file, lines]] : [];
        }),
      ),
    };
  } catch (error) {
    return cannot(message(error));
  }
}

/** Réglages rendus par `agentModules.bind`. */
interface BoundAgent {
  provider: Provider;
  model?: string | null;
  effort?: string | null;
  autonomy: Autonomy;
}

/** Ce qui change dans la conversation pour suivre ce qu’impose son module ; rien : `null`. */
export function boundChanges(conversation: Conversation, agent: BoundAgent): Partial<Conversation> | null {
  const next: Partial<Conversation> = {};
  if (agent.provider !== conversation.provider) {
    next.provider = agent.provider;
    // Un autre harnais ne reprend pas la session : la suivante rejoue l’historique.
    next.sessionId = undefined;
  }
  if ((agent.model ?? undefined) !== conversation.model) next.model = agent.model ?? undefined;
  if ((agent.effort ?? undefined) !== conversation.effort) next.effort = agent.effort ?? undefined;
  if (agent.autonomy !== conversation.autonomy) next.autonomy = agent.autonomy;
  return Object.keys(next).length ? next : null;
}

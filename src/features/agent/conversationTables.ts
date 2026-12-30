/**
 * État vivant des conversations, hors du magasin affiché : une table par sujet, par conversation (ou par tour). Rien
 * ici ne dépend de l’écran, sauf la partie marquée : c’est ce qui suivrait le travail hors de la fenêtre.
 */
import type { HarnessSession } from "./harness";
import type { Conversation, Turn } from "./model";
import type { SessionReason } from "./thread";

export type Live = { session: HarnessSession; signature: string };

export const tables = {
  sessions: new Map<string, Live>(),
  /** Session neuve décidée au début d’un tour du fil (AP-15), lue par l’ouverture de la session. */
  rotations: new Map<string, { reason: SessionReason; topic?: string }>(),
  /**
   * Génération de la session vivante de chaque conversation. Fermer une session pour en ouvrir une autre (modèle ou
   * autonomie changés) ne doit pas terminer le tour en cours : ses derniers événements sont ignorés.
   */
  generations: new Map<string, number>(),
  /** Attentes de fin de tour, pour les pages qui lancent un agent et en attendent la réponse. */
  turnWaiters: new Map<string, Array<(turn: Turn) => void>>(),
  saveTimers: new Map<string, ReturnType<typeof setTimeout>>(),
  /** Conversations dont le dernier enregistrement a échoué : retentées par `retrySave` et à la fermeture. */
  failedSaves: new Set<string>(),
  /**
   * Tours partis sans photo de départ (budget dépassé, photos trop lentes) : leur photo de fin est prise quand même, pour
   * servir de départ au tour suivant. Photos et budget vivent dans le cœur (`turn_photos.rs`, comme T3 Code).
   */
  photoless: new Set<string>(),
  /**
   * Réponses interrompues dont la session est gardée, tant que le harnais n’a pas confirmé l’arrêt : ses derniers
   * événements sont ignorés. La fonction rend le verdict : confirmé (`true`), ou session à fermer.
   */
  interrupts: new Map<string, (confirmed: boolean) => void>(),
  /** Dernier signe du CLI pour le tour en cours de chaque conversation, pour la surveillance du silence. */
  lastEventAt: new Map<string, number>(),
  /**
   * Sessions ouvertes en reprenant une session du harnais, tant que la reprise n’est pas confirmée par un premier
   * événement. Une reprise refusée (session introuvable dans le CLI) est rattrapée par une session neuve ; les erreurs
   * reçues d’ici là sont retenues.
   */
  resuming: new Map<string, { errors: string[] }>(),
  /**
   * Tour de chaque élément reçu depuis le dernier envoi, comme `itemTurnIds` de OneApp : après une orientation, la
   * suite d’une activité commencée avant elle reste dans son tour au lieu d’apparaître en double dans le suivant.
   */
  itemTurns: new Map<string, Map<string, string>>(),
  /** Conversations dont un message est en train d’être glissé dans la réponse : la surveillance du silence attend. */
  steering: new Set<string>(),
  /**
   * Accusés reçus pour un message qui n’est pas encore un tour : celui qu’on glisse dans la réponse en cours. Le
   * harnais peut accuser réception avant de rendre la main ; le tour créé ensuite reprend cet état.
   */
  earlyDeliveries: new Map<string, "received" | "processing">(),
  /** Réponse finie pendant qu’un message s’y glissait : sa fin attend de savoir à qui elle revient. */
  heldIdle: new Set<string>(),
  /**
   * Message glissé que l’agent n’a peut-être pas pris avant de finir (son tour, par conversation) : le harnais l’ouvre
   * alors lui-même, et cette première fin n’est pas la sienne.
   */
  awaited: new Map<string, string>(),
  /** Cette première fin, mise de côté (son tour, par conversation) : sans suite du harnais, c’est la bonne. */
  heldEnds: new Map<string, string>(),
  /**
   * Tour fini faute de suite (par conversation) : une suite tardive le rouvre. Gardé jusqu’au tour suivant ; le temps que
   * Claude Code accuse réception de celui-ci, ce qui arrive est encore à lui (`fed` : il en est arrivé).
   */
  unended: new Map<string, { turnId: string; snapshot: Turn["snapshot"]; fed?: boolean }>(),
  /** Tours rouverts, ou complétés après coup : leur vraie fin se dit, la première n’ayant rien dit. */
  revived: new Set<string>(),
  /** Tours partis alors qu’une suite pouvait encore arriver : leur fin peut être celle d’avant, ils restent à rouvrir. */
  doubtful: new Set<string>(),
  /** Commandes de fond arrêtées par l’utilisateur, par `conversation:tâche` (AP-151). */
  userStopped: new Set<string>(),
  /** Le tour pendant lequel le travail d’un tour `worker-` a été lancé : sa suite en descend (AP-182). */
  launchedIn: new Map<string, string>(),
  // ── Ce qui ne sert qu’à l’écran ────────────────────────────────────────────────────────────
  pendingStream: new Map<string, Conversation>(),
  /** Dernier instant où une réponse en cours d’écriture a montré du nouveau (`streamText.ts`). */
  shownAt: new Map<string, number>(),
  /** Échanges déjà rangés en archive (AP-122), encore montrés dans un fil que l’utilisateur regarde. */
  movedTurns: new Map<string, Set<string>>(),
  /** Notifications déjà montrées, une par tour et par sorte, comme dans OneApp. */
  announced: new Set<string>(),
  // ── Sans écran ────────────────────────────────────────────────────────────────────────────
  /** Relectures des travaux gardés, une à la fois par conversation. */
  taskLoads: new Map<string, Promise<void>>(),
  /** Sessions en cours de fermeture : la suivante de la même conversation attend que le CLI soit arrêté. */
  closings: new Map<string, Promise<void>>(),
  deliveries: new Map<string, Promise<void>>(),
  /** Tours dont le lancement n’a encore rien rendu (AP-185). */
  launches: new Set<string>(),
  /** Règle de délégation que connaît la session ouverte de chaque conversation d’Alfred. */
  knownTeam: new Map<string, string>(),
  /** Heure du dernier relevé des travaux de fond donné à chaque fil. */
  knownNews: new Map<string, number>(),
};

export const nextGeneration = (id: string) => {
  const generation = (tables.generations.get(id) ?? 0) + 1;
  tables.generations.set(id, generation);
  return generation;
};

/**
 * Pont entre la pastille et les conversations d’agent (AP-2, AP-3). Le cœur demande un message à la coquille
 * (`pill:agent`), comme un passage d’automatisation : les conversations tournent dans la fenêtre principale (ou celle
 * des agents), pas dans la pastille.
 *
 * - Dit ou écrit dans la pastille : le fil d’Alfred (AP-15), visible ensuite dans sa page. L’identifiant du fil revient
 *   au cœur, qui le garde à la place de l’ancienne conversation « Pastille » (restée dans l’historique d’Alfred).
 * - Réponse à une question (`ask_user`, carte d’accord) : la conversation qui l’a posée. Disparue entre-temps : la
 *   réponse est refusée avec la raison, rien n’est envoyé ailleurs. Une question posée pendant une automatisation nomme
 *   son agent (`agent:<id>`) : la réponse va dans son fil (AP-53).
 *
 * Le message est glissé dans la réponse si l’agent travaille (AP-137) ; la coquille rend le dernier message de son tour.
 * Un message glissé dans la réponse clôt le tour de la pastille : la fin de cette réponse vaut pour les deux (AP-38).
 * La durée maximale est tenue par le cœur (`ask_ui`).
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { windowOwned } from "../../lib/windowOwned";
import { isSecondaryWindow } from "../../shell/pageWindowMode";
import { useShell } from "../../shell/store";
import { stopEntrusted } from "../agent/delegation";
import { aboutTurn, hasRunningWork, markedText, PILL_TURN, type Turn } from "../agent/model";
import { useAgents, waitForTurn } from "../agent/store";
import { ensureThread, openThread } from "../agent/threadActions";
import { noteUserWords, sendUserMessage } from "../agent/userWords";
import { letOwnerClaimFirst, openConversation, runsHere } from "../automations/agentRuns";
import { openSettings } from "../settings/open";
import { hush } from "../voice/api";
import { isSpokenRequest } from "../voice/spokenRequest";
import { threadTarget } from "./waiting";
import { bindWork } from "./work";

export interface PillAgentRequest {
  requestId: string;
  conversation: string;
  text: string;
  /** Consignes jointes au message (pastille, question d’origine), sans identifiant. */
  contexts: Array<{ title: string; text: string }>;
  /** Dit dans la pastille, hors d’une question : le fil d’Alfred (AP-15), quel que soit l’identifiant envoyé. */
  pastille: boolean;
  /** Ce que l’utilisateur a dit ou choisi lui-même, sans la mise en forme du message. */
  said?: string | null;
  /** Action déjà faite par Alfred, sur l’accord de l’utilisateur (AP-111) : le fil en garde la trace, sans tour de l’agent. */
  done?: string | null;
}

export interface PillAgentAnswer {
  conversation: string;
  status: "done" | "error" | "cancelled" | "gone";
  text: string;
  /** Le sujet que l’agent a écrit (AP-143). */
  subject?: string;
  /** Le tour qui a répondu : le cœur n’annonce chaque tour qu’une fois (AP-161). */
  turn?: string;
  /** Début du tour qui a répondu : le cœur sait si ce tour n’a fait que confier le travail (AP-58). */
  startedAt?: number;
  /** Un sous-agent du harnais travaille encore : la voix attend le résultat (AP-134). */
  working?: boolean;
  error?: string;
}

/** La conversation à écrire : le fil d’Alfred pour la pastille ; pour une réponse, la conversation qui a demandé. */
async function target(request: PillAgentRequest): Promise<string | PillAgentAnswer> {
  if (!useAgents.getState().ready) await useAgents.getState().load();
  const asker = threadTarget(request.conversation);
  if (request.pastille || asker) {
    const thread = await ensureThread(asker);
    await useAgents.getState().ensureLoaded(thread);
    if (!useAgents.getState().loaded[thread])
      throw new Error(useAgents.getState().loadError ?? messages().pill.conversationUnreadable);
    return thread;
  }
  // `ensureLoaded` ne rejette pas : une conversation listée mais pas lue est une panne, pas une absence. Elle n’est
  // jamais remplacée par une neuve du même identifiant.
  await useAgents.getState().ensureLoaded(request.conversation);
  const store = useAgents.getState();
  const found = store.loaded[request.conversation];
  if (!found && store.headers.some((header) => header.id === request.conversation))
    throw new Error(store.loadError ?? messages().pill.conversationUnreadable);
  if (found && !found.archived) return found.id;
  const p = messages().pill;
  return {
    conversation: request.conversation,
    status: "gone",
    text: "",
    error: found ? p.conversationArchived : p.conversationDeleted,
  };
}

/** La dire reste à celle-ci si elle seule a été faite à la voix. */
function answeredByLater(id: string, messageId: string, turn: Turn): boolean {
  if (turn.status !== "done" || turn.id === messageId || !turn.id.startsWith(PILL_TURN)) return false;
  const turns = useAgents.getState().loaded[id]?.turns ?? [];
  const own = turns.findIndex((item) => item.id === messageId);
  if (own < 0 || turns.findIndex((item) => item.id === turn.id) < own) return false;
  return !isSpokenRequest(turns[own].user) || isSpokenRequest(turn.user);
}

/** Envoie le message, attend la fin de son tour et rend la réponse de l’agent. */
export async function runPillRequest(request: PillAgentRequest): Promise<PillAgentAnswer> {
  const found = await target(request);
  if (typeof found !== "string") return found;
  const id = found;
  if (request.said) noteUserWords(id, request.said);
  const messageId = `${PILL_TURN}${request.requestId}`;
  if (request.done) {
    await useAgents.getState().record(id, messageId, request.text, request.done);
    return { conversation: id, status: "done", text: "" };
  }
  // Le tour attendu est le sien : un tour de l’utilisateur peut finir avant.
  const ours = (async () => {
    for (;;) {
      const turn = await waitForTurn(id);
      if (turn.id === messageId) return turn;
      const own = useAgents.getState().loaded[id]?.turns.find((item) => item.id === messageId);
      if (own && own.status !== "running") return turn;
      // Après une erreur ou un arrêt, la file attend un geste de l’utilisateur. Ici il a déjà parlé, et la pastille
      // attend : sans cet envoi, elle dirait « Alfred réfléchit… » sans que rien ne parte (AP-64).
      if (turn.status !== "done" && useAgents.getState().runtime[id]?.queued.some((item) => item.id === messageId))
        // Sans attendre : son tour peut finir avant que l’envoi ne rende la main.
        void useAgents
          .getState()
          .sendQueuedNow(id, messageId, { keepReply: true })
          .catch((error: unknown) => console.warn("Message de la pastille non relancé :", error));
    }
  })();
  await sendUserMessage(
    id,
    {
      text: request.text,
      attachments: [],
      contexts: request.contexts.map((context) => ({ id: crypto.randomUUID(), ...context })),
    },
    messageId,
  );
  const turn = await ours;
  // Une demande de la pastille plus récente s’est glissée dans cette réponse : elle la montre et la dit, une fois.
  if (answeredByLater(id, messageId, turn))
    return { conversation: id, status: "done", text: "", startedAt: Date.now() };
  const status = turn.status === "error" ? "error" : turn.status === "cancelled" ? "cancelled" : "done";
  return {
    conversation: id,
    status,
    turn: turn.id,
    text: markedText(turn),
    ...marks(turn),
    startedAt: turn.startedAt,
    ...(hasRunningWork(useAgents.getState().runtime[id]) ? { working: true } : {}),
    ...(turn.error ? { error: turn.error } : {}),
  };
}

/** Le sujet et la demande que l’agent a écrits (AP-143, AP-145). */
function marks(turn: Turn): { subject?: string; request?: string } {
  const { subject, request } = aboutTurn(turn);
  return { ...(subject ? { subject } : {}), ...(request ? { request } : {}) };
}

const handled = new Set<string>();

/**
 * Demandes réservées par cette fenêtre et pas encore rendues. Un rechargement perd le suivi de leur tour, mais la
 * réservation reste au cœur : personne d’autre ne répondrait, et la pastille attendrait son échéance d’une heure.
 */
const taken = windowOwned("alfred.pillRequests");
/** Celles du chargement précédent : à clore, pas à suivre. */
const orphans = new Set(taken.read());

/**
 * Ce qu’est devenue une demande coupée par le rechargement. Rien ne repart seul : l’agent a pu commencer le travail.
 * Une réponse finie juste avant revient ; une demande restée dans la file y attend un geste, et la pastille le dit.
 */
async function interrupted(request: PillAgentRequest): Promise<PillAgentAnswer> {
  const found = await target(request);
  if (typeof found !== "string") return found;
  const messageId = `${PILL_TURN}${request.requestId}`;
  const { loaded, runtime } = useAgents.getState();
  const last = loaded[found]?.turns.at(-1);
  if (last?.id === messageId && last.status === "done")
    return {
      conversation: found,
      status: "done",
      turn: messageId,
      text: markedText(last),
      ...marks(last),
      startedAt: last.startedAt,
    };
  const waits = runtime[found]?.queued.some((item) => item.id === messageId);
  const p = messages().pill;
  return {
    conversation: found,
    status: "cancelled",
    text: "",
    error: waits ? p.reloadedWhileQueued : p.reloadedWhileRunning,
  };
}

/** Rend au cœur la réponse ou la panne d’une demande réservée, puis l’oublie. */
async function settle(request: PillAgentRequest, work: (request: PillAgentRequest) => Promise<PillAgentAnswer>) {
  const { requestId } = request;
  try {
    await invoke("ui.resolve", { requestId, result: await work(request) });
  } catch (error) {
    await invoke("ui.resolve", { requestId, error: errorMessage(error) }).catch((failure: unknown) =>
      console.warn("Panne de la pastille non remise au cœur :", failure),
    );
  }
  taken.disown(requestId);
}

async function handle(request: PillAgentRequest) {
  if (handled.has(request.requestId)) return;
  handled.add(request.requestId);
  if (orphans.has(request.requestId)) return settle(request, interrupted);
  await letOwnerClaimFirst(request.conversation);
  let claimed: boolean;
  try {
    claimed = await invoke<boolean>("ui.claim", { requestId: request.requestId });
  } catch (error) {
    // Pas de réservation : une autre interface la prend, ou le cœur dit la panne dans la pastille à l’échéance.
    console.warn("Message de la pastille non réservé :", error);
    return;
  }
  if (!claimed) return;
  taken.own(request.requestId);
  await settle(request, runPillRequest);
}

/** « Arrêter » une activité de la pastille (AP-10) : le tour d’une conversation, ou les tâches d’une coordinatrice. */
export interface PillStopRequest {
  requestId: string;
  conversation?: string;
  coordinator?: string;
}

/** Arrête vraiment, ou rejette avec la raison : la pastille dit alors que l’arrêt n’a pas pu se faire. */
export async function runPillStop(request: PillStopRequest) {
  const agents = useAgents.getState();
  if (request.coordinator) {
    void hush().catch((error: unknown) => console.warn("Voix non coupée à l’arrêt des tâches :", error));
    // Pas `stopDelegates` : un refus doit revenir à la pastille, pas finir en notification dans la coquille.
    await stopEntrusted(request.coordinator);
    return true;
  }
  if (!request.conversation) throw new Error(messages().pill.activities.stopFailed);
  await agents.stop(request.conversation);
  return true;
}

async function handleStop(request: PillStopRequest) {
  if (handled.has(request.requestId)) return;
  handled.add(request.requestId);
  // Seule l’interface qui fait tourner la conversation sait interrompre sa session.
  if (request.conversation) await letOwnerClaimFirst(request.conversation);
  let claimed: boolean;
  try {
    claimed = await invoke<boolean>("ui.claim", { requestId: request.requestId });
  } catch (error) {
    // Pas de réservation : une autre interface la prend, ou le cœur dit l’arrêt impossible à l’échéance (10 s).
    console.warn("Arrêt de la pastille non réservé :", error);
    return;
  }
  if (!claimed) return;
  try {
    await invoke("ui.resolve", { requestId: request.requestId, result: await runPillStop(request) });
  } catch (error) {
    await invoke("ui.resolve", { requestId: request.requestId, error: errorMessage(error) }).catch((failure: unknown) =>
      console.warn("Arrêt de la pastille non remis au cœur :", failure),
    );
  }
}

/** Une activité qui dure le tour (AP-10) : l’interface qui fait tourner ce tour dit au cœur quand il finit. */
async function watchTurn(conversation: string) {
  if (!runsHere(conversation)) return;
  await waitForTurn(conversation);
  await invoke("pill.activities.turnEnded", { conversation });
}

let bound = false;

/**
 * À appeler une fois au démarrage, dans la fenêtre principale et celle des agents. Reprend les demandes faites avant
 * l’ouverture de la coquille. « Ouvrir la conversation » (`pill:open`) n’est suivi que par la fenêtre principale.
 */
export function bindPillAgent() {
  if (bound) return;
  bound = true;
  onNativeEvent("pill:agent", (payload) => void handle(payload as PillAgentRequest));
  void invoke<PillAgentRequest[]>("ui.waiting", { name: "pill:agent" }).then(
    (waiting) => {
      // Une demande close pendant le rechargement (échéance, arrêt) n’attend plus rien.
      const open = new Set((waiting ?? []).map((request) => request.requestId));
      taken.disown(...[...orphans].filter((id) => !open.has(id)));
      for (const request of waiting ?? []) void handle(request);
    },
    (error: unknown) => console.warn("Messages de la pastille en attente non lus :", error),
  );
  onNativeEvent("pill:stop", (payload) => void handleStop(payload as PillStopRequest));
  void invoke<PillStopRequest[]>("ui.waiting", { name: "pill:stop" }).then(
    (waiting) => {
      for (const request of waiting ?? []) void handleStop(request);
    },
    (error: unknown) => console.warn("Arrêts de la pastille en attente non lus :", error),
  );
  onNativeEvent("pill:turnWatch", (payload) => {
    const { conversation } = payload as { conversation: string };
    watchTurn(conversation).catch((error: unknown) => console.warn("Fin de tour non remise à la pastille :", error));
  });
  if (!isSecondaryWindow()) {
    // Une fenêtre secondaire reçoit une copie des conversations : la fenêtre principale seule suit leur travail.
    bindWork();
    onNativeEvent("pill:open", (payload) => {
      const { agent, conversation, page, settings } = payload as Record<string, string | undefined>;
      if (settings) {
        openSettings(settings);
        return;
      }
      if (agent) {
        openThread(agent).catch((error: unknown) => console.warn("Fil non ouvert :", error));
        return;
      }
      if (page) {
        useShell.getState().openPage(page);
        return;
      }
      if (conversation)
        openConversation(conversation).catch((error: unknown) => console.warn("Conversation non ouverte :", error));
    });
  }
}

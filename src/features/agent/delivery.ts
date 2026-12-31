/** Du message de l’utilisateur à la session de son agent. */

import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { recordMonitorEvent } from "../../shell/performance/performanceMonitor";
import { isSpokenRequest } from "../voice/api";
import { tables } from "./conversationTables";
import { type createMessageQueue, slideTurns } from "./messageQueue";
import { type QueuedMessage, requestTurn, type Turn, type UserMessage, WORKER_TURN } from "./model";
import { type createSessionOpening, sessionHours, signature } from "./sessionOpening";
import type { createSessionRelease } from "./sessionRelease";
import type { AgentState } from "./storeTypes";
import { sessionRotation } from "./thread";
import type { createThreadWriting } from "./threadWriting";
import type { createTurnEnd } from "./turnEnd";
import { startBaseline } from "./turnPhoto";
import { createTurnText, openedTurn } from "./turnPreparation";

const {
  sessions,
  interrupts,
  lastEventAt,
  resuming,
  itemTurns,
  steering,
  earlyDeliveries,
  heldIdle,
  awaited,
  heldEnds,
  unended,
  doubtful,
  userStopped,
  launchedIn,
  launches,
  knownTeam,
} = tables;

const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
/** Refus qui disent que le harnais n’a rien reçu. Tout autre échec laisse le doute : l’accusé tranche. */
const NOT_RECEIVED =
  /ne prépare plus de réponse|est fermée|prépare déjà une réponse|not ?steerable|no active turn|expected (active )?turn/i;
/** Après la fin d’un sous-agent natif, le temps où une réponse du harnais est la sienne (AP-87). */
const WORKER_WAKE_MS = 2 * 60_000;
const newId = (): string => crypto.randomUUID();
const message = (error: unknown) => errorMessage(error);

/** Remise des messages au harnais : envoi, message glissé dans la réponse, accusés, et ce que le harnais fait suivre. */
export function createDelivery({
  get,
  writing: { current, patchConversation, patchRuntime, patchTurn },
  save,
  queue: { setQueue },
  opening: { ensureSession, rotate },
  stopSession,
  dropSession,
  finishTurn,
  watchSilence,
}: {
  get: () => AgentState;
  writing: ReturnType<typeof createThreadWriting>;
  save: (id: string) => Promise<boolean>;
  queue: ReturnType<typeof createMessageQueue>;
  opening: ReturnType<typeof createSessionOpening>;
  stopSession: ReturnType<typeof createSessionRelease>["stopSession"];
  dropSession: ReturnType<typeof createSessionRelease>["dropSession"];
  finishTurn: ReturnType<typeof createTurnEnd>["finishTurn"];
  watchSilence: () => void;
}) {
  const withTeam = createTurnText({ current, headers: () => get().headers, patchConversation });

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
    patchConversation(id, (latest) => ({ ...latest, turns: slideTurns(latest, turn, answer), updatedAt: Date.now() }));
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

  const startTurn = async (id: string, userMessage: UserMessage, turnId = newId(), retryOf?: string) => {
    const conversation = current(id);
    if (!conversation) return;
    // Fil d’un agent (AP-15) : session périmée, trop longue, ou sujet nouveau demandé par l’agent. Une relance garde
    // la session de son tour.
    const rotation = retryOf ? null : sessionRotation(conversation, Date.now(), sessionHours());
    const previousTurn = conversation.turns.at(-1)?.id;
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
    patchConversation(id, (latest) => openedTurn(latest, turn, get().headers));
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
    watchSilence();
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

  return { restartFresh, failDelivery, acknowledge, patchItem, openWorkerTurn, deliverNow, startTurn, failUnstarted };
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

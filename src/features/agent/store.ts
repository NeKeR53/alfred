/**
 * Conversations d’agents : liste, relevé de chaque tour et session vivante dans le harnais. Les sessions restent
 * ouvertes d’un message à l’autre ; changer de harnais, de modèle ou d’autonomie en rouvre une au message suivant.
 * Une session au repos depuis 10 min est fermée pour libérer son CLI ; une session qui ne peut pas être reprise est
 * remplacée par une session neuve qui reçoit l’historique à côté de ses consignes.
 */

import { create } from "zustand";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { ALFRED_AGENT, BUILDER_AGENT, rosterStore } from "../roster/api";
import { hush } from "../voice/api";
import { currentLabel } from "./agentLabel";
import { threadShowing } from "./backgroundWork";
import { followedCard } from "./cardSettings";
import { createConversationLoading, idleRuntime, withoutTurns } from "./conversationLoading";
import { createConversationSaving } from "./conversationSaving";
import { tables } from "./conversationTables";
import { core } from "./core";
import { createDelivery } from "./delivery";
import { type AgentTask, usableProvider } from "./harness";
import { createHarnessEvents, keepTasks } from "./harnessEvents";
import { ahead, createMessageQueue, hasImmediate, nextWaiting } from "./messageQueue";
import { type Conversation, cleanConversationTitle, MAX_QUEUED_MESSAGES, preparedMessage, type Turn } from "./model";
import { listedConversations } from "./pageOrigin";
import { CARD_WAIT_MS, cardOfThread, createSessionOpening } from "./sessionOpening";
import { createSessionRelease } from "./sessionRelease";
import { createSpaceLoading, DEFAULTS, rememberSelected } from "./spaceLoading";
import type { AgentState } from "./storeTypes";
import { threadOf } from "./thread";
import { createThreadUpkeep, IDLE_SESSION_MS } from "./threadUpkeep";
import { createThreadWriting } from "./threadWriting";
import { needsAutoTitle } from "./titling";
import { createTurnAnnouncements } from "./turnAnnouncements";
import { createTurnEnd } from "./turnEnd";

export { isPlanCall, MAX_KEPT_TASKS } from "./harnessEvents";
export type { AgentDefaults, AgentState, ForkPoint, NewConversation, SendOptions } from "./storeTypes";

const {
  sessions,
  turnWaiters,
  saveTimers,
  movedTurns,
  failedSaves,
  photoless,
  interrupts,
  lastEventAt,
  resuming,
  announced,
  itemTurns,
  steering,
  earlyDeliveries,
  heldIdle,
  awaited,
  heldEnds,
  unended,
  revived,
  doubtful,
  userStopped,
  pendingStream,
  shownAt,
  taskLoads,
} = tables;

/** Titre d’une conversation neuve, dans la langue en cours ; celui des autres langues reste reconnu. */
export const newConversationTitle = () => messages().agent.newConversation;

const newId = (): string => crypto.randomUUID();
const message = (error: unknown) => errorMessage(error);

/** Rouages internes du magasin. */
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
export const useAgents = create<AgentState>((set, get, store) => {
  const writing = createThreadWriting({ get, set, scheduleSave: (id) => scheduleSave(id) });
  const { current, flushStream, addCourse, flushCourses, patchConversation, patchTurn, patchRuntime } = writing;

  const { save, scheduleSave } = createConversationSaving({
    current,
    queued: (id) => get().runtime[id]?.queued ?? [],
    blocked: () => Boolean(get().loadError),
    saved: () => {
      if (!failedSaves.size && get().saveError) set({ saveError: undefined });
    },
    refused: (id, error) => {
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
    },
  });

  const queue = createMessageQueue({
    queued: (id) => get().runtime[id]?.queued ?? [],
    patchRuntime,
    changed: (id) => {
      if (get().loaded[id]) scheduleSave(id);
    },
    deliver: (id, queuedId) => deliverNow(id, queuedId),
  });
  const { setQueue, inTurn, pump, poke } = queue;

  const announcements = createTurnAnnouncements({ current, get });
  const { isViewed, announce, announceSystem } = announcements;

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

  const { shut, stopSession, interruptSession, dropSession, closeAllSessions, releaseIdleSessions } =
    createSessionRelease({ current, runtime: (id) => get().runtime[id] ?? idleRuntime, settleTasks });

  const turnEnd = createTurnEnd({
    get,
    writing,
    save,
    queue,
    announcements,
    dropSession,
    startTurn: (id, userMessage, turnId) => delivery.startTurn(id, userMessage, turnId),
    failUnstarted: (id) => delivery.failUnstarted(id),
  });
  const { tellLate, reopen, finishTurn, silenceWatch } = turnEnd;

  const opening = createSessionOpening({
    get,
    writing,
    onEvent: (id, generation, launched) => onEvent(id, generation, launched),
    shut,
  });
  const { applyCard } = opening;

  const delivery = createDelivery({
    get,
    writing,
    save,
    queue,
    opening,
    stopSession,
    dropSession,
    finishTurn,
    watchSilence: () => silenceWatch.start(),
  });
  const { restartFresh, acknowledge, patchItem, openWorkerTurn, startTurn } = delivery;
  // La file est créée avant la remise : elle la prend ici.
  function deliverNow(id: string, queuedId: string) {
    return delivery.deliverNow(id, queuedId);
  }

  const onEvent = createHarnessEvents({
    poke,
    restartFresh,
    current,
    headers: () => get().headers,
    patchTurn,
    patchConversation,
    patchRuntime,
    patchItem,
    openWorkerTurn,
    reopen,
    acknowledge,
    tellLate,
    settleTasks,
    finishTurn,
    stopSession,
    flushCourses,
    addCourse,
    announceSystem,
    announce,
    isViewed,
  });

  const upkeep = createThreadUpkeep({
    get,
    set,
    subscribe: store.subscribe,
    writing,
    save,
    isViewed,
    releaseIdleSessions,
    closeAllSessions,
    space: () => spaceLoading.space(),
  });
  const { dropMoved, tidyThreads } = upkeep;

  const spaceLoading = createSpaceLoading({
    get,
    set,
    leave: () => {
      flushStream();
      // Les CLI se ferment en arrière-plan : les conversations du nouvel espace ne les attendent pas.
      void closeAllSessions();
      upkeep.forgetSpace();
    },
    loaded: () => upkeep.startBackground(),
  });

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
      writing.stopStream();
      silenceWatch.stop();
      spaceLoading.forget();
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

    load: spaceLoading.load,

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
      await core.settingsSet({ key: "agents.defaults", value: defaults });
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

    ensureLoaded: createConversationLoading({ current, set, restoreTasks, tasksUnread }),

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
      void core.agentsWatchesCancelConversation({ conversation: id }).catch(() => undefined);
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
      const pending = hasImmediate(runtime.queued);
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
      const next = nextWaiting(get().runtime[id]?.queued);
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
          await core.agentPagesInherit({ from: source.id, to: created.id });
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

    reorderQueued: queue.reorderQueued,
    moveQueued: queue.moveQueued,
    sendQueuedNow: queue.sendQueuedNow,
    editQueued: queue.editQueued,
    unqueue: queue.unqueue,

    async cancel(id, options) {
      // Le tour est arrêté tout de suite à l’écran, sans attendre la confirmation du CLI.
      const turn = current(id)?.turns.at(-1);
      const running = turn?.status === "running";
      // Les questions que la réponse arrêtée a posées dans la pastille n’attendent plus.
      if (running)
        void core
          .pillWithdraw({ conversation: id, since: turn.startedAt })
          .catch((error: unknown) => console.warn("Questions de la réponse arrêtée non retirées :", error));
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
        pending = core
          .agentsTaskList<AgentTask[] | null>({ conversation: id })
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

    async remove(id) {
      void core.agentsWatchesCancelConversation({ conversation: id }).catch(() => undefined);
      patchRuntime(id, (runtime) => ({ ...runtime, queued: [] }));
      await dropSession(id, "drop");
      pendingStream.delete(id);
      shownAt.delete(id);
      clearTimeout(saveTimers.get(id));
      saveTimers.delete(id);
      failedSaves.delete(id);
      await core.conversationsDelete({ id });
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
          await core.spaceUndoTurn(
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

/** Un tour se défait par ses deux photos, ou par son commit s’il date d’avant les photos. */
export function undoable(turn: Turn): boolean {
  return Boolean(turn.snapshot?.after || turn.commit);
}

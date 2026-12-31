import { splitContract } from "./backgroundWork";
import { tables } from "./conversationTables";
import { type createMessageQueue, hasImmediate, nextWaiting, unsent } from "./messageQueue";
import {
  finalQuestion,
  isFollowUp,
  lastAssistantText,
  plainText,
  requestTurn,
  type Turn,
  type UserMessage,
} from "./model";
import type { createSessionRelease } from "./sessionRelease";
import type { AgentState, AgentStore } from "./storeTypes";
import type { createThreadWriting } from "./threadWriting";
import type { createTurnAnnouncements } from "./turnAnnouncements";
import { endSnapshot } from "./turnPhoto";
import { createSilenceWatch, type WatchedTurn } from "./watchdog";

/** États d’une activité close : une autre reste ouverte jusqu’à la fin du tour. */
const SETTLED_ACTIVITY = new Set<string>(["completed", "failed", "cancelled", "stopped"]);

type ThreadWriting = ReturnType<typeof createThreadWriting>;

const {
  turnWaiters,
  photoless,
  lastEventAt,
  resuming,
  steering,
  heldIdle,
  awaited,
  heldEnds,
  unended,
  revived,
  doubtful,
  closings,
  launches,
} = tables;

/**
 * Fin d’un tour, reprise d’une fin prise trop tôt, et surveillance du silence. Ce qui enchaîne sur l’envoi arrive par
 * les arguments.
 */
export function createTurnEnd({
  agents,
  get,
  writing: { current, flushStream, patchConversation, patchRuntime, patchTurn },
  save,
  queue: { setQueue, poke },
  announcements,
  dropSession,
  startTurn,
  failUnstarted,
}: {
  agents: AgentStore;
  get: () => AgentState;
  writing: ThreadWriting;
  save: (id: string) => Promise<boolean>;
  queue: ReturnType<typeof createMessageQueue>;
  announcements: ReturnType<typeof createTurnAnnouncements>;
  dropSession: ReturnType<typeof createSessionRelease>["dropSession"];
  startTurn: (id: string, userMessage: UserMessage, turnId: string) => Promise<void>;
  failUnstarted: (id: string) => void;
}) {
  const { isViewed } = announcements;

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
    announcements.late(id, turn, question, viewed);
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
    if (status !== "done" && get().runtime[id]?.queued.some((item) => item.sending)) setQueue(id, unsent);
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
    // La suite d’une mission (retour d’un sous-agent ou d’une commande, suivi perdu) revient à Alfred (AP-151).
    const followed = isFollowUp(turn.id) ? requestTurn(conversation.turns)?.user.mission : undefined;
    // Un nouveau message est déjà parti : la suite (file, vérification, annonces) revient à la fin de son tour.
    const replaced = current(id)?.turns.at(-1)?.id !== turn.id;
    // Le message suivant de la file part aussitôt : seule la fin du dernier tour est annoncée. Comme OneApp, la file
    // n’enchaîne qu’après un tour mené à son terme : après une erreur ou un arrêt, elle attend l’utilisateur.
    // Un message déjà en train de partir (glissé dans la réponse) n’est pas renvoyé : il deviendra son propre tour.
    // Les mots de l’utilisateur pas encore remis passent avant la file : ils partent maintenant (`poke`), la file
    // reprend à la fin de leur tour.
    const pendingNow = hasImmediate(get().runtime[id]?.queued);
    const waiting = nextWaiting(get().runtime[id]?.queued);
    const idle = (get().runtime[id]?.status ?? "idle") === "idle";
    const next = !replaced && !pendingNow && status === "done" && idle ? waiting : undefined;
    if (next) setQueue(id, (queued) => queued.filter((item) => item.id !== next.id));
    // Ce qui s’est passé, rendu avant que le message suivant parte. La fin prise faute de suite n’annonce rien : la
    // vraie, si elle vient, le fera.
    if (!silent && finished)
      announcements.ended({
        id,
        conversation,
        turn: finished,
        question,
        late,
        viewed,
        followed: Boolean(followed),
        last: !replaced && !next,
      });
    if (replaced) return;
    if (next) {
      void startTurn(id, next.message, next.id).catch(() => undefined);
      return;
    }
    if (pendingNow) poke(id);
    if (!silent && followed && finished && status !== "cancelled")
      void import("./delegation")
        .then(({ reportFollowUp }) => reportFollowUp(agents, followed.task, finished))
        .catch((error: unknown) => console.warn("Suite de la mission non rendue à Alfred :", error));
  };

  /** Arrêt d’un tour par la surveillance du silence : le CLI muet est fermé, le tour finit en erreur. */
  const failSilent = (id: string, reason: string) => {
    void dropSession(id);
    patchTurn(id, (turn) => ({ ...turn, error: reason }));
    void finishTurn(id, "error");
  };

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
              runtime?.approvals.length || runtime?.status === "connecting" || steering.has(latest.id),
            ),
            // Un tour qui a reçu un accusé, un élément, une carte ou une réponse a démarré : il garde tout son temps.
            launching:
              launches.has(turn.id) &&
              turn.delivery === "sending" &&
              !turn.items.length &&
              !runtime?.approvals.length &&
              runtime?.status !== "responding",
          },
        ];
      }),
    fail: failSilent,
    end: (id) => giveUp(id),
    unstarted: (id) => failUnstarted(id),
  });

  return { tellLate, reopen, finishTurn, silenceWatch };
}

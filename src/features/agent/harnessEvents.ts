/** Écoute des événements d’un harnais : ce que chacun change dans la conversation, son tour et ses tâches. */
import { messages } from "../../i18n";
import { currentLabel } from "./agentLabel";
import { tables } from "./conversationTables";
import { type AgentTask, type ApprovalRequest, type HarnessEvent, noteLaunched } from "./harness";
import {
  boundedActivityContent,
  type Conversation,
  type ConversationHeader,
  type ConversationRuntime,
  type Turn,
  type TurnItem,
} from "./model";
import type { CourseItem } from "./taskCourse";

const {
  generations,
  interrupts,
  lastEventAt,
  heldEnds,
  resuming,
  itemTurns,
  unended,
  steering,
  heldIdle,
  awaited,
  sessions,
} = tables;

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

export /** Harnais et modèle demandés à l’ouverture d’une session. */
type Asked = Pick<Conversation, "provider" | "model">;

/** Tâches gardées par conversation : au-delà, les plus anciennes tâches finies sont oubliées. */
export const MAX_KEPT_TASKS = 500;

/** Tâches de la session, bornées : toutes celles en cours, puis les plus récentes des finies. */
export function keepTasks(tasks: Record<string, AgentTask>): Record<string, AgentTask> {
  const all = Object.values(tasks);
  if (all.length <= MAX_KEPT_TASKS) return tasks;
  const finished = all.filter((task) => task.status !== "running").sort((a, b) => (b.endedAt ?? 0) - (a.endedAt ?? 0));
  const kept = [...all.filter((task) => task.status === "running"), ...finished].slice(0, MAX_KEPT_TASKS);
  return Object.fromEntries(kept.map((task) => [task.taskId, task]));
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

const upsertItem = (items: TurnItem[], item: TurnItem): TurnItem[] => {
  const index = items.findIndex((candidate) => candidate.id === item.id && candidate.kind === item.kind);
  if (index < 0) return [...items, item];
  const next = [...items];
  next[index] = item;
  return next;
};

export interface HarnessEvents {
  poke: (id: string) => void;
  restartFresh: (id: string, refusal: string) => Promise<void>;
  current: (id: string) => Conversation | undefined;
  headers: () => ConversationHeader[];
  patchTurn: (id: string, change: (turn: Turn) => Turn) => void;
  patchConversation: (
    id: string,
    change: (conversation: Conversation) => Conversation,
    options?: { stream?: boolean },
  ) => void;
  patchRuntime: (id: string, change: (runtime: ConversationRuntime) => ConversationRuntime) => void;
  patchItem: (id: string, itemId: string, change: (turn: Turn) => Turn) => void;
  openWorkerTurn: (id: string) => void;
  reopen: (id: string) => void;
  acknowledge: (id: string, clientId: string, state: "received" | "processing") => void;
  tellLate: (id: string, turnId: string) => void;
  settleTasks: (id: string) => void;
  finishTurn: (id: string, status: Turn["status"]) => Promise<void>;
  stopSession: (id: string) => void;
  flushCourses: () => void;
  addCourse: (id: string, taskId: string, item: CourseItem, append?: boolean) => void;
  announceSystem: (kind: string, id: string, title: string, body?: string) => void;
  announce: (kind: "attention", id: string, message: string, inPill: { told: boolean }) => void;
  isViewed: (id: string) => boolean;
}

/** L’écouteur d’une session : `generation` écarte les événements d’une session remplacée. */
export function createHarnessEvents({
  poke,
  restartFresh,
  current,
  headers,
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
}: HarnessEvents) {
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
        const title = asking ? currentLabel(asking, headers()) : "Alfred";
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

  return onEvent;
}

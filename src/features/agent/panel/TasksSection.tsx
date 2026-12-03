import { useEffect, useState } from "react";
import { type BackgroundTask, BackgroundTasks, type DetailSection, type FinishedBackgroundTask, Link } from "socle-ui";
import { notify } from "../../../shell/notifications";
import { activityItems } from "../Activities";
import type { AgentTask, TaskActivity } from "../harness";
import type { Conversation, ConversationHeader } from "../model";
import type { ConversationState } from "../summary";
import { TaskDetail, turnActivity } from "./TaskDetail";

/**
 * Délégués d’une coordinatrice, comme tâches de fond de sa conversation : en cours tant que leur conversation
 * travaille ou attend une réponse, puis réussis ou en échec. Le titre est celui de leur conversation (« clé · délégué »).
 */
export function delegateTasks(
  conversations: readonly ConversationHeader[],
  coordinator: string,
  stateOf: (id: string) => ConversationState,
): AgentTask[] {
  return conversations
    .filter((header) => header.parent === coordinator)
    .map((header) => {
      const state = stateOf(header.id);
      const running = state === "working" || state === "waiting" || state === "attention";
      return {
        taskId: `delegue:${header.id}`,
        kind: "agent" as const,
        title: header.title,
        background: true,
        status: running ? ("running" as const) : state === "error" ? ("failed" as const) : ("completed" as const),
        startedAt: header.createdAt,
        ...(running ? {} : { endedAt: header.updatedAt }),
        stoppable: false,
      };
    });
}

/** Conversation d’un délégué, d’après sa tâche. */
const delegateOf = (task: AgentTask) =>
  task.taskId.startsWith("delegue:") ? task.taskId.slice("delegue:".length) : undefined;

/** Une commande qui bloque la réponse ne compte comme tâche qu’au-delà de cette durée : un `ls` n’est pas une tâche. */
export const LONG_COMMAND_MS = 5000;

/**
 * Tâches montrées : les commandes lancées en arrière-plan et les sous-agents, toujours ; une commande qui bloque la
 * réponse, seulement si elle dure (en cours depuis `LONG_COMMAND_MS`, ou finie après au moins autant).
 */
export function shownTasks(tasks: readonly AgentTask[], now: number) {
  const long = (task: AgentTask) => (task.endedAt ?? now) - task.startedAt >= LONG_COMMAND_MS;
  const shown = tasks.filter((task) => task.background || task.kind === "agent" || long(task));
  const running = shown.filter((task) => task.status === "running").sort((a, b) => a.startedAt - b.startedAt);
  const finished = shown
    .filter((task) => task.status !== "running")
    .sort((a, b) => (b.endedAt ?? b.startedAt) - (a.endedAt ?? a.startedAt));
  return { running, finished };
}

/**
 * Heure du panneau des tâches : elle avance chaque seconde tant qu’une commande en cours n’a pas encore atteint
 * `LONG_COMMAND_MS`, pour qu’elle apparaisse dès qu’elle dure. Les durées affichées avancent seules (`BackgroundTasks`).
 */
export function useTaskClock(tasks: readonly AgentTask[]) {
  const [, tick] = useState(0);
  const waiting = tasks.some(
    (task) =>
      task.status === "running" &&
      !task.background &&
      task.kind !== "agent" &&
      Date.now() - task.startedAt < LONG_COMMAND_MS,
  );
  useEffect(() => {
    if (!waiting) return;
    const timer = setInterval(() => tick((count) => count + 1), 1000);
    return () => clearInterval(timer);
  }, [waiting]);
  return Date.now();
}

/** Tâches finies listées : les plus récentes ; le compte les dit toutes. */
export const SHOWN_FINISHED = 50;

/** Étape en cours d’un sous-agent : son dernier outil encore ouvert, sinon son dernier outil. */
export function taskStep(task: AgentTask, activities: readonly TaskActivity[] = []): string | undefined {
  if (task.status !== "running") return undefined;
  const last = [...activities].reverse().find((activity) => activity.status === "running") ?? activities.at(-1);
  if (!last) return undefined;
  const item = activityItems(turnActivity(task, last)).at(-1);
  return item && [item.verb, item.object].filter(Boolean).join(" ");
}

/**
 * Section « Tâches en arrière-plan » du panneau de la conversation : commandes de fond, sous-agents et commandes
 * longues. Une tâche en cours dit sa durée et son étape, s’arrête quand l’agent sait l’arrêter seule, et se déplie sur
 * son déroulé ; les tâches finies se déplient depuis leur compte. Rien tant qu’aucune tâche n’a été vue.
 */
export function tasksSection(
  tasks: readonly AgentTask[],
  now: number,
  {
    conversation,
    activities = {},
    onStop,
    onOpen,
  }: {
    conversation: Conversation;
    /** Outils de chaque sous-agent (`ConversationRuntime.taskActivities`). */
    activities?: Readonly<Record<string, TaskActivity[]>>;
    onStop: (taskId: string) => Promise<void>;
    /** Ouvre la conversation d’un délégué. */
    onOpen: (conversationId: string) => void;
  },
): DetailSection | undefined {
  const { running, finished } = shownTasks(tasks, now);
  if (!running.length && !finished.length) return undefined;
  const stop = (task: AgentTask) => () =>
    onStop(task.taskId).catch((error: unknown) => {
      notify({
        title: "Tâche non arrêtée",
        description: error instanceof Error ? error.message : String(error),
        tone: "error",
      });
    });
  const common = (task: AgentTask) => {
    const delegate = delegateOf(task);
    return {
      id: task.taskId,
      title: task.title,
      kind: task.kind,
      startedAt: task.startedAt,
      detail: delegate ? (
        <Link onPress={() => onOpen(delegate)}>Ouvrir la conversation</Link>
      ) : (
        <TaskDetail conversation={conversation} task={task} activities={activities[task.taskId]} />
      ),
    };
  };
  const items: BackgroundTask[] = running.map((task) => ({
    ...common(task),
    step: taskStep(task, activities[task.taskId]),
    ...(task.stoppable ? { onStop: stop(task) } : {}),
  }));
  const history: FinishedBackgroundTask[] = finished.slice(0, SHOWN_FINISHED).map((task) => ({
    ...common(task),
    status: task.status === "failed" ? "error" : task.status === "stopped" ? "stopped" : "done",
    endedAt: task.endedAt ?? task.startedAt,
  }));
  return {
    id: "conversation-tasks",
    title: "Tâches en arrière-plan",
    summary: running.length ? { label: `${running.length} en cours`, tone: "info" } : undefined,
    content: (
      <BackgroundTasks
        tasks={items}
        history={history}
        finished={finished.length}
        failed={finished.filter((task) => task.status === "failed").length}
      />
    ),
  };
}

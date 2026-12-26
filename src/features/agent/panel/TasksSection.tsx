import { useEffect, useState } from "react";
import { type BackgroundTask, BackgroundTasks, type DetailSection, type FinishedBackgroundTask } from "socle-ui";
import { messages } from "../../../i18n";
import { type AgentCard, conversationLabel } from "../agentLabel";
import { type AgentTask, knownModels } from "../harness";
import { PROVIDER_LABEL } from "../harness/types";
import type { ConversationHeader } from "../model";
import type { ConversationState } from "../summary";
import { modelNameOf } from "./agentPreferences";

/**
 * Délégués d’une coordinatrice, comme tâches de fond de sa conversation : en cours tant que leur conversation
 * travaille ou attend une réponse, puis réussis ou en échec. Le titre est celui de leur conversation (« clé · délégué ») ;
 * celui d’une tâche portée par un module dit à qui elle est confiée (« Tâche confiée à OpenCode · qwen3 (module Notes) »).
 */
export function delegateTasks(
  conversations: readonly ConversationHeader[],
  coordinator: string,
  stateOf: (id: string) => ConversationState,
  agents: readonly AgentCard[] = [],
): AgentTask[] {
  return conversations
    .filter((header) => header.parent === coordinator)
    .map((header) => {
      const state = stateOf(header.id);
      const running = state === "working" || state === "waiting" || state === "attention";
      return {
        taskId: `delegue:${header.id}`,
        kind: "agent" as const,
        title: header.entrusted
          ? `${entrustedLine(header.entrusted, header.launched)} · ${conversationLabel(header, agents)}`
          : conversationLabel(header, agents),
        background: true,
        status: running ? ("running" as const) : state === "error" ? ("failed" as const) : ("completed" as const),
        startedAt: header.createdAt,
        ...(running ? {} : { endedAt: header.updatedAt }),
        stoppable: false,
      };
    });
}

/** « Tâche confiée à OpenCode · qwen3 (module Notes, secret) » : le changement de modèle, quand il a lieu. */
function entrustedLine(
  entrusted: NonNullable<ConversationHeader["entrusted"]>,
  launched: ConversationHeader["launched"],
): string {
  const t = messages().agent;
  return t.tree.entrusted(
    PROVIDER_LABEL[entrusted.provider],
    modelNameOf(entrusted, knownModels(entrusted.provider), launched) ?? t.defaultModel,
    entrusted.module,
    entrusted.secret === true,
  );
}

/** Une commande qui bloque la réponse ne compte comme tâche qu’au-delà de cette durée : un `ls` n’est pas une tâche. */
const LONG_COMMAND_MS = 5000;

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
export function useSeconds(ticking: (now: number) => boolean) {
  // L’heure est un état, relevé à chaque seconde : lue pendant l’affichage, `Date.now()` y serait figée par React
  // Compiler.
  const [now, setNow] = useState(() => Date.now());
  const live = ticking(now);
  useEffect(() => {
    if (!live) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [live]);
  return now;
}

export function useTaskClock(tasks: readonly AgentTask[]) {
  // Une commande arrivée depuis le dernier relevé compte comme en attente, et relance aussitôt les relevés.
  return useSeconds((now) =>
    tasks.some(
      (task) =>
        task.status === "running" &&
        !task.background &&
        task.kind !== "agent" &&
        now - task.startedAt < LONG_COMMAND_MS,
    ),
  );
}

/** Tâches finies listées : les plus récentes ; le compte les dit toutes. */
export const SHOWN_FINISHED = 50;

/** Tâches d’une conversation, prêtes pour `BackgroundTasks` et `ActivityPanel` de socle-ui. */
export interface TaskRows {
  running: BackgroundTask[];
  /** Les finies, la plus récente d’abord, au plus `SHOWN_FINISHED` ; `finished` les compte toutes. */
  history: FinishedBackgroundTask[];
  finished: number;
  failed: number;
}

/**
 * Commandes de fond, sous-agents et commandes longues. Une tâche s’arrête quand l’agent sait l’arrêter seule, et s’ouvre
 * dans une modale.
 */
export function taskRows(
  tasks: readonly AgentTask[],
  now: number,
  {
    onStop,
    onOpen,
  }: {
    /** Arrête une tâche ; l’échec se dit. */
    onStop: (taskId: string) => Promise<void>;
    /** Ouvre la modale d’une tâche. */
    onOpen: (taskId: string) => void;
  },
): TaskRows {
  const { running, finished } = shownTasks(tasks, now);
  const common = (task: AgentTask) => ({
    id: task.taskId,
    title: task.title,
    kind: task.kind,
    startedAt: task.startedAt,
    onOpen: () => onOpen(task.taskId),
  });
  return {
    running: running.map((task) => ({
      ...common(task),
      ...(task.stoppable ? { onStop: () => onStop(task.taskId) } : {}),
    })),
    history: finished.slice(0, SHOWN_FINISHED).map((task) => ({
      ...common(task),
      status: task.status === "failed" ? "error" : task.status === "stopped" ? "stopped" : "done",
      endedAt: task.endedAt ?? task.startedAt,
    })),
    finished: finished.length,
    failed: finished.filter((task) => task.status === "failed").length,
  };
}

/**
 * Section « Tâches en arrière-plan » du suivi des conversations (fenêtre Agent détachée, page agent d’un module) ; rien
 * tant qu’aucune tâche n’a été vue. À droite de la page Agent, les mêmes lignes sont dans le suivi
 * (`AgentActivity.tsx`).
 */
export function tasksSection({ running, history, finished, failed }: TaskRows): DetailSection | undefined {
  if (!running.length && !finished) return undefined;
  return {
    id: "conversation-tasks",
    title: messages().agent.tasks.background,
    // Point à gauche du titre (D-698), avec le nombre de tâches en cours.
    ...(running.length
      ? {
          indicator: {
            tone: "running" as const,
            label: messages().agent.tasks.runningCount(running.length),
            count: running.length,
          },
        }
      : {}),
    content: <BackgroundTasks tasks={running} history={history} finished={finished} failed={failed} />,
  };
}

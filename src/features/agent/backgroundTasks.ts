/**
 * Tâches de fond d’une session, en lecture seule (AP-87) : commandes lancées en arrière-plan et sous-agents natifs du
 * harnais, ses workers. Pour la vue des tâches de fond du panneau de droite, dont la maquette se fait à part : rien
 * ici ne s’affiche. Chaque harnais les annonce (`task`, `taskActivity`) et le magasin les garde dans le runtime de la
 * conversation, sans les enregistrer : elles vivent avec la session.
 */
import type { AgentTask, TaskActivity } from "./harness";
import type { ConversationRuntime } from "./model";
import { useAgents } from "./store";

export interface BackgroundTask extends AgentTask {
  /** Ce que fait le sous-agent, outil par outil, du plus ancien au plus récent ; vide pour une commande. */
  activities: readonly TaskActivity[];
}

const NO_ACTIVITIES: readonly TaskActivity[] = [];

/** Tâches de fond du runtime : celles qui tournent d’abord, par ordre de départ, puis les finies, la plus récente d’abord. */
export function backgroundTasksOf(
  runtime: Pick<ConversationRuntime, "tasks" | "taskActivities"> | undefined,
): BackgroundTask[] {
  const tasks = Object.values(runtime?.tasks ?? {}).filter((task) => task.background || task.kind === "agent");
  const running = tasks.filter((task) => task.status === "running").sort((a, b) => a.startedAt - b.startedAt);
  const finished = tasks
    .filter((task) => task.status !== "running")
    .sort((a, b) => (b.endedAt ?? b.startedAt) - (a.endedAt ?? a.startedAt));
  return [...running, ...finished].map((task) => ({
    ...task,
    activities: runtime?.taskActivities?.[task.taskId] ?? NO_ACTIVITIES,
  }));
}

/** Tâches de fond de la conversation `id`, mises à jour au fil des événements du harnais. */
export function useBackgroundTasks(id: string | undefined): BackgroundTask[] {
  const tasks = useAgents((state) => (id ? state.runtime[id]?.tasks : undefined));
  const activities = useAgents((state) => (id ? state.runtime[id]?.taskActivities : undefined));
  return backgroundTasksOf({ tasks, taskActivities: activities });
}

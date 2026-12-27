/**
 * Les agents de la pastille (AP-98, AP-103) : tous, dans l’ordre du menu, au travail ou non. Une activité menée par un
 * agent est une de ses tâches ; ce qu’Alfred fait lui-même (écouter une réunion) reste à part.
 *
 * Chemin de chargement : les agents au travail arrivent avec l’état des activités, avec l’icône que la coquille connaît ;
 * la liste des agents (`roster.list`) la met à jour. Lente, en panne ou incomplète, elle ne retient rien et n’efface pas
 * cette icône.
 */

import type { Hue } from "socle-ui";
import type { AgentDrawing } from "../roster/agentDrawing";
import { ALFRED_AGENT } from "../roster/ids";
import type { ActivitiesView, PillActivity, PillCard, PillTask } from "./activities";

/** Agent d’une tâche confiée sans agent de métier (`agent_traces::WORKER`) : il n’a pas de fil à lui. */
export const WORKER_AGENT = "worker";

/** Une tâche montrée sous le nom de son agent ; `activity` : elle ne vit que par son activité. */
interface AgentTask extends PillTask {
  activity?: string;
  /** Ce que l’agent dit faire là, dans ce tour : « Lit le mail de Paul Morel ». */
  doing?: string;
}

/** Un agent de la pastille et ce qu’il fait ; sans tâche, son nom seul. */
export interface PillAgent {
  id: string;
  name: string;
  icon?: string | null;
  /** Son logo (D-722), en adresse `data:`. */
  iconUrl?: string | null;
  /** Le dessin de son icône (AP-164). */
  glyph?: AgentDrawing | null;
  /** Sa couleur (D-722). */
  hue?: Hue | null;
  /** Son travail a échoué, et l’utilisateur ne l’a pas encore vu : anneau rouge (AP-65). */
  failed?: boolean;
  tasks: AgentTask[];
}

export interface PillTeam {
  /** Agents à montrer, dans l’ordre du menu : un disque ne change pas de place quand un autre commence. */
  agents: PillAgent[];
  /** Ce que fait Alfred lui-même. */
  alfred: PillAgent;
  /** Activités d’Alfred, la principale d’abord. */
  own: PillActivity[];
}

export function teamOf(view: ActivitiesView, roster: readonly PillCard[], alfredName: string): PillTeam {
  const { activities, workers = [] } = view;
  const seen: PillCard[] = [...workers, ...roster];
  const rank = (id: string) => {
    const at = roster.findIndex((card) => card.id === id);
    return at < 0 ? roster.length : at;
  };
  const cards = seen
    .filter((card, index) => card.id !== ALFRED_AGENT && seen.findIndex((one) => one.id === card.id) === index)
    .sort((a, b) => rank(a.id) - rank(b.id));
  const taken = new Set<string>();
  const withTasks = ({ id, name, icon }: PillCard, mine: (activity: PillActivity) => boolean): PillAgent => {
    const tasks: AgentTask[] = [...(workers.find((worker) => worker.id === id)?.tasks ?? [])];
    const running = new Set(tasks.map((task) => task.conversation));
    for (const activity of activities) {
      if (taken.has(activity.id)) continue;
      const conversation = activity.open?.kind === "conversation" ? activity.open.target : undefined;
      // Le travail d’un tour est déjà une tâche ; une réunion écoutée depuis ce tour en est une autre.
      const known = activity.kind !== "listening" && conversation !== undefined && running.has(conversation);
      if (!known && !mine(activity)) continue;
      if (id !== ALFRED_AGENT) taken.add(activity.id);
      // Déclarée par l’agent dans son tour : elle précise la tâche. « travail » est la tâche elle-même.
      if (known && activity.kind !== "working") {
        const at = tasks.findIndex((task) => task.conversation === conversation);
        const task = tasks[at];
        if (task && !task.doing) tasks[at] = { ...task, doing: activity.detail ?? activity.label };
      }
      if (!known)
        tasks.push({
          conversation: conversation ?? activity.id,
          title: activity.label,
          step: activity.detail ?? "",
          startedAt: activity.startedAt,
          activity: activity.id,
        });
    }
    const known = roster.find((card) => card.id === id);
    return {
      id,
      name,
      icon: known?.icon ?? icon ?? null,
      ...(known?.iconUrl ? { iconUrl: known.iconUrl } : {}),
      ...(known?.glyph ? { glyph: known.glyph } : {}),
      ...(known?.hue ? { hue: known.hue } : {}),
      ...(known?.alerts ? { failed: true } : {}),
      tasks,
    };
  };
  const agents = cards.map((card) => withTasks(card, (activity) => activity.source === card.name));
  // Un tour d’Alfred est déjà une de ses tâches. Un autre « travail » sans tâche est le passage d’un agent pas encore connu.
  const alfred = withTasks({ id: ALFRED_AGENT, name: alfredName }, (activity) => activity.kind !== "working");
  return { agents, alfred, own: activities.filter((activity) => !taken.has(activity.id)) };
}

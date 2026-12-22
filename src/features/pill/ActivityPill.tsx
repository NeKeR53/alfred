/**
 * Qui travaille, dans la pastille (AP-58). Les avatars des agents flottent au-dessus d’Alfred : ceux qui travaillent, et
 * ceux qui ont travaillé depuis l’ouverture. Un anneau tourne autour de celui qui travaille ; un clic montre ses tâches
 * et ouvre son fil. Ce qu’Alfred fait lui-même en arrière-plan (écouter une réunion) prolonge sa barre à droite, et un
 * clic sur son avatar montre toutes ses tâches. Jamais « Mails travaille » dans la barre : l’avatar le dit.
 *
 * Chemin de chargement : les agents arrivent avec l’état des activités, avec l’icône que la coquille
 * connaît ; la liste des agents (`roster.list`) la met à jour. Lente, en panne ou incomplète, elle ne retient rien et
 * n’efface pas cette icône.
 */
import { Square } from "lucide-react";
import { type FloatingAction, type FloatingActivity, FloatingAgents, FloatingTasks, type Hue } from "socle-ui";
import { useT } from "../../i18n";
import { AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT } from "../roster/ids";
import type { ActivitiesView, PillActivity, PillCard, PillTask } from "./activities";

/** Agent d’une tâche confiée sans agent de métier (`agent_traces::WORKER`) : il n’a pas de fil à lui. */
export const WORKER_AGENT = "worker";

/** Une tâche montrée sous le nom de son agent ; `activity` : elle ne vit que par son activité. */
interface AgentTask extends PillTask {
  activity?: string;
  stoppable?: boolean;
}

/** Un agent de la pastille et ce qu’il fait ; sans tâche, il a fini. */
export interface PillAgent {
  id: string;
  name: string;
  icon?: string | null;
  /** Son logo (D-722), en adresse `data:`. */
  iconUrl?: string | null;
  /** Sa couleur (D-722). */
  hue?: Hue | null;
  /** Son travail a échoué, et l’utilisateur ne l’a pas encore vu : anneau rouge (AP-65). */
  failed?: boolean;
  tasks: AgentTask[];
}

export interface PillTeam {
  /** Agents à montrer, dans l’ordre du menu : un avatar ne change pas de place quand un autre commence. */
  agents: PillAgent[];
  /** Ce que fait Alfred lui-même. */
  alfred: PillAgent;
  /** Activités d’Alfred, la principale d’abord. */
  own: PillActivity[];
}

/** Les agents qui travaillent ou ont travaillé : une activité menée par un agent est une de ses tâches. */
export function teamOf(view: ActivitiesView, roster: readonly PillCard[], alfredName: string): PillTeam {
  const { activities, workers = [], rested = [] } = view;
  const seen: PillCard[] = [
    ...workers,
    ...rested.filter((agent) => !workers.some((worker) => worker.id === agent.id)),
    ...roster.filter((card) => card.alerts || activities.some((activity) => activity.source === card.name)),
  ];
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
      if (!known)
        tasks.push({
          conversation: conversation ?? activity.id,
          title: activity.label,
          step: activity.detail ?? "",
          startedAt: activity.startedAt,
          activity: activity.id,
          stoppable: activity.stoppable,
        });
    }
    const known = roster.find((card) => card.id === id);
    return {
      id,
      name,
      icon: known?.icon ?? icon ?? null,
      ...(known?.iconUrl ? { iconUrl: known.iconUrl } : {}),
      ...(known?.hue ? { hue: known.hue } : {}),
      ...(known?.alerts ? { failed: true } : {}),
      tasks,
    };
  };
  const agents = cards.map((card) => withTasks(card, (activity) => activity.source === card.name));
  const alfred = withTasks({ id: ALFRED_AGENT, name: alfredName }, () => true);
  return { agents, alfred, own: activities.filter((activity) => !taken.has(activity.id)) };
}

interface Labels {
  stop: string;
}

const stopAction = (labels: Labels): FloatingAction => ({
  id: "stop",
  label: labels.stop,
  isPrimary: true,
  icon: <Square fill="currentColor" aria-hidden="true" />,
});

/**
 * Ce qui prolonge la barre d’Alfred, ou rien. « Alfred travaille » seul n’apprend rien : l’anneau le dit déjà. Pendant
 * qu’il réfléchit, l’étape de son plan est dans la barre.
 */
export function backgroundOf(
  own: readonly PillActivity[],
  { works, thinks, labels }: { works: string; thinks: boolean; labels: Labels },
): FloatingActivity | null {
  const main = own.find((activity) => activity.kind !== "working" || (!thinks && activity.label !== works));
  if (!main) return null;
  return {
    id: main.id,
    kind: main.kind,
    label: main.label,
    startedAt: main.startedAt,
    ...(main.detail ? { detail: main.detail } : {}),
    ...(main.progress !== undefined ? { progress: main.progress } : {}),
    ...(main.stoppable ? { actions: [stopAction(labels)] } : {}),
  };
}

/** Les tâches de l’agent choisi, et « Ouvrir » : son fil dans Alfred. */
export function AgentTasks({
  agent,
  onStop,
  onOpen,
  onClose,
}: {
  agent: PillAgent;
  onStop: (task: AgentTask) => void;
  onOpen: () => void;
  onClose: () => void;
}) {
  const p = useT().pill;
  const works = p.work.works(agent.name);
  return (
    <FloatingTasks
      name={agent.name}
      tasks={agent.tasks.map((task) => ({
        id: task.activity ?? task.conversation,
        title: task.title || task.step || works,
        ...(task.title && task.step && task.step !== works ? { detail: task.step } : {}),
        ...(task.stoppable === false ? {} : { actions: [stopAction(p.activities)] }),
      }))}
      onAction={(id) => {
        const task = agent.tasks.find((one) => (one.activity ?? one.conversation) === id);
        if (task) onStop(task);
      }}
      onOpen={onOpen}
      onClose={onClose}
    />
  );
}

/** Les avatars des agents, posés au-dessus d’Alfred. */
export function AgentFaces({
  agents,
  selectedId,
  onSelect,
}: {
  agents: readonly PillAgent[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  return (
    <FloatingAgents
      agents={agents.map((agent) => ({
        id: agent.id,
        name: agent.name,
        isWorking: agent.tasks.length > 0,
        isFailed: agent.failed === true,
        icon: <AgentIcon id={agent.id} {...(agent.icon ? { icon: agent.icon } : {})} size={14} />,
        // Logo ou couleur de l’agent (D-722) : socle-ui les dessine dans l’avatar.
        ...(agent.iconUrl ? { logo: agent.iconUrl } : {}),
        ...(agent.hue ? { hue: agent.hue } : {}),
      }))}
      selectedId={selectedId}
      onSelect={onSelect}
    />
  );
}

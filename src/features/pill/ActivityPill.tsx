/**
 * Les deux étages de la pastille au repos, et celui du haut pendant un échange (AP-39, AP-50). En haut, l’avatar de
 * chaque agent, avec un anneau qui tourne tant qu’il travaille ; un clic montre ses tâches en cours. En bas, Alfred : ce
 * qu’il fait, ou qui travaille pour lui.
 *
 * Rien n’est jamais masqué : quand l’utilisateur parle à Alfred, lit sa réponse ou répond à une question (`busy`), la
 * place du bas est prise et l’activité d’Alfred monte à côté des avatars. Tout vient de socle-ui (`FloatingAgents`,
 * `FloatingTasks`, `FloatingPill`), à la même largeur.
 *
 * Chemin de chargement : les agents au travail arrivent avec l’état des activités ; les autres avatars avec la liste des
 * agents (`roster.list`), lue quand la pastille paraît. Lente ou en panne, elle ne retient rien.
 */
import { ArrowUpRight, Square } from "lucide-react";
import { useState } from "react";
import {
  type FloatingAction,
  type FloatingActivity,
  type FloatingAgent,
  FloatingAgents,
  FloatingPill,
  FloatingTasks,
} from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { AGENT_HUE, AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT } from "../roster/ids";
import {
  hideActivities,
  openActivity,
  type PillActivity,
  type PillCard,
  type PillTask,
  type PillWorker,
  stopActivity,
  stopTask,
  useActivities,
} from "./activities";
import { openAgent } from "./api";
import { MessageSurface } from "./MessageSurface";

/** Précision d’une activité, au plus (socle-ui, D-690). */
const MAX_DETAIL = 70;

/** Une tâche montrée sous le nom de son agent ; `activity` : elle ne vit que par son activité. */
interface AgentTask extends PillTask {
  activity?: string;
}

/** Un agent de la pastille et ce qu’il fait ; sans tâche, il est libre. */
export interface PillAgent {
  id: string;
  name: string;
  icon?: string | null;
  tasks: AgentTask[];
}

/** Les activités d’Alfred, et chaque agent avec ses tâches : une activité menée par un agent est une de ses tâches. */
export function teamOf(
  activities: readonly PillActivity[],
  workers: readonly PillWorker[],
  roster: readonly PillCard[],
): { own: PillActivity[]; agents: PillAgent[] } {
  const cards: PillCard[] = [
    ...roster,
    ...workers.filter((worker) => !roster.some((card) => card.id === worker.id)),
  ].filter((card) => card.id !== ALFRED_AGENT);
  const taken = new Set<string>();
  const agents = cards.map((card) => {
    const tasks: AgentTask[] = [...(workers.find((worker) => worker.id === card.id)?.tasks ?? [])];
    const running = new Set(tasks.map((task) => task.conversation));
    for (const activity of activities) {
      const conversation = activity.open?.kind === "conversation" ? activity.open.target : undefined;
      const known = conversation !== undefined && running.has(conversation);
      if (!known && activity.source !== card.name) continue;
      taken.add(activity.id);
      if (!known)
        tasks.push({
          conversation: conversation ?? activity.id,
          title: activity.label,
          step: activity.detail ?? "",
          startedAt: activity.startedAt,
          activity: activity.id,
        });
    }
    return { id: card.id, name: card.name, icon: card.icon, tasks };
  });
  return { own: activities.filter((activity) => !taken.has(activity.id)), agents };
}

const face = (id: string, icon?: string | null) => ({
  icon: <AgentIcon id={id} icon={icon} size={14} />,
  hue: AGENT_HUE,
});

/** L’étage du haut. Avec celui du bas, seul à lire les niveaux du son : rien d’autre ne suit leurs 10 par seconde. */
function Top({
  own,
  agents,
  selectedId,
  onSelect,
}: {
  /** Activités d’Alfred qui n’ont pas la place du bas. */
  own: PillActivity[];
  agents: PillAgent[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  const levels = useActivities((state) => state.levels);
  const measured = useActivities((state) => state.view.activities[0]?.id);
  const shown: FloatingAgent[] = [
    ...own.map((activity) => ({
      id: activity.id,
      name: activity.label,
      sign: activity.kind,
      isWorking: true,
      ...(activity.kind === "listening" && activity.id === measured && levels.length > 0 ? { levels } : {}),
    })),
    ...agents.map((agent) => ({
      id: agent.id,
      name: agent.name,
      isWorking: agent.tasks.length > 0,
      ...face(agent.id, agent.icon),
    })),
  ];
  return <FloatingAgents agents={shown} selectedId={selectedId} onSelect={onSelect} />;
}

interface Labels {
  stop: string;
  open: string;
}

const stopAction = (labels: Labels): FloatingAction => ({
  id: "stop",
  label: labels.stop,
  icon: <Square fill="currentColor" aria-hidden="true" />,
});
const openAction = (labels: Labels): FloatingAction => ({
  id: "open",
  label: labels.open,
  icon: <ArrowUpRight aria-hidden="true" />,
});

const hide = () => void hideActivities().catch((error: unknown) => console.warn("Activités non cachées :", error));

/** L’activité d’Alfred, sur deux lignes, avec ses boutons. */
function Own({
  activity,
  name,
  labels,
  onAction,
}: {
  activity: PillActivity;
  name: string;
  labels: Labels;
  onAction: (action: string) => void;
}) {
  const levels = useActivities((state) => state.levels);
  const measured = useActivities((state) => state.view.activities[0]?.id);
  const floating: FloatingActivity = {
    id: activity.id,
    kind: activity.kind,
    label: activity.label,
    startedAt: activity.startedAt,
    ...(activity.detail ? { detail: activity.detail } : {}),
    ...(activity.progress !== undefined ? { progress: activity.progress } : {}),
    ...(activity.kind === "listening" && activity.id === measured && levels.length > 0 ? { levels } : {}),
    actions: [...(activity.stoppable ? [stopAction(labels)] : []), ...(activity.open ? [openAction(labels)] : [])],
  };
  return (
    <FloatingPill
      name={name}
      state={{ kind: "activity", activity: floating, ...face(ALFRED_AGENT) }}
      onAction={onAction}
      onDismiss={hide}
    />
  );
}

/** Alfred n’a rien en cours, ses agents si : il dit qui travaille, et la tâche s’il n’y en a qu’une. */
function Team({ agents, name }: { agents: PillAgent[]; name: string }) {
  const t = useT().pill.work;
  const [first] = agents;
  if (!first) return null;
  const alone = agents.length === 1 ? first.tasks : [];
  const detail = alone.length === 1 ? alone[0]?.title || alone[0]?.step || "" : "";
  const label = agents.length > 1 ? t.many(agents.length) : t.works(first.name);
  return (
    <FloatingPill
      name={name}
      state={{
        kind: "activity",
        activity: {
          id: "team",
          kind: "working",
          label: [...label].length > 40 ? t.many(1) : label,
          ...(detail && [...detail].length <= MAX_DETAIL ? { detail } : {}),
        },
        ...face(ALFRED_AGENT),
      }}
      onDismiss={hide}
    />
  );
}

/** `busy` : une question, la dictée ou une réponse tient la place du bas. */
export function ActivityPill({ busy }: { busy: boolean }) {
  const p = useT().pill;
  const { activities, shown, workers = [] } = useActivities((state) => state.view);
  const notice = useActivities((state) => state.notice);
  const setNotice = useActivities((state) => state.setNotice);
  const [picked, setPicked] = useState<string | null>(null);

  // Cachée (Échap, réglage) : rien, sauf pendant un échange, où les agents restent au-dessus.
  const visible = shown || busy;
  const roster = useActivities((state) => state.roster);
  const { own, agents } = teamOf(activities, workers, roster);
  const agent = agents.find((one) => one.id === picked);
  const chosen = own.find((activity) => activity.id === picked);
  const main = chosen ?? (busy ? undefined : own[0]);
  // Au repos, l’activité du bas quitte le haut. Pendant un échange, elle y reste : un second clic la referme.
  const above = busy ? own : own.filter((activity) => activity !== main);
  const working = agents.filter((one) => one.tasks.length > 0);

  const act = (work: Promise<{ stopped: boolean; message?: string | null } | null>) =>
    void work.then(
      (answer) =>
        setNotice(answer && (!answer.stopped || answer.message) ? (answer.message ?? p.activities.stopFailed) : null),
      (error: unknown) => setNotice(errorMessage(error)),
    );
  const onOwn = (id: string, action: string) =>
    act(action === "open" ? openActivity(id).then(() => null) : stopActivity(id));
  const onTask = (id: string) => {
    const task = agent?.tasks.find((one) => one.conversation === id);
    if (task) act(task.activity ? stopActivity(task.activity) : stopTask(task.conversation));
  };

  if (!visible && !notice) return null;
  return (
    <>
      {visible && agent ? (
        <FloatingTasks
          name={agent.name}
          {...face(agent.id, agent.icon)}
          tasks={agent.tasks.map((task) => ({
            id: task.conversation,
            title: task.title || task.step || p.work.works(agent.name),
            startedAt: task.startedAt,
            ...(task.title && task.step && task.step !== p.work.works(agent.name) ? { detail: task.step } : {}),
            actions: [stopAction(p.activities)],
          }))}
          onAction={onTask}
          onOpen={() => act(openAgent(agent.id).then(() => null))}
          onClose={() => setPicked(null)}
        />
      ) : null}
      {visible && above.length + agents.length > 0 ? (
        <Top
          own={above}
          agents={agents}
          selectedId={agent?.id ?? chosen?.id ?? null}
          onSelect={(id) => setPicked(id === picked ? null : id)}
        />
      ) : null}
      {notice ? (
        <MessageSurface
          state={{ kind: "ask", message: notice, actions: [{ id: "close", label: p.close }] }}
          title={p.card.failed}
          onAction={() => setNotice(null)}
          onDismiss={() => setNotice(null)}
        />
      ) : visible && main ? (
        <Own activity={main} name={p.name} labels={p.activities} onAction={(action) => onOwn(main.id, action)} />
      ) : visible && !busy ? (
        <Team agents={working} name={p.name} />
      ) : null}
    </>
  );
}

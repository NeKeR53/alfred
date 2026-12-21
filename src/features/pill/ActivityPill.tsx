/**
 * Ce qui tourne en arrière-plan, au-dessus de la pastille (AP-10, AP-39). Deux étages : en haut, les autres agents et
 * les autres activités, un mot chacun ; dessous, l’activité d’Alfred avec « Arrêter » et « Ouvrir ».
 *
 * Rien n’est jamais masqué : quand l’utilisateur parle à Alfred, lit sa réponse ou répond à une question (`busy`), la
 * place du bas est prise et l’activité d’Alfred monte dans la pastille du haut. Un clic en haut montre une activité et
 * ses boutons. Tout vient de socle-ui (`FloatingAgents`, `FloatingPill`) ; rien n’est coupé ici, le cœur refuse un
 * libellé trop long.
 */
import { ArrowUpRight, Square } from "lucide-react";
import { useState } from "react";
import { type FloatingActivity, type FloatingAgent, FloatingAgents, FloatingPill } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { AGENT_HUE, AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT } from "../roster/ids";
import {
  hideActivities,
  openActivity,
  type PillActivity,
  type PillWorker,
  stopActivity,
  useActivities,
} from "./activities";
import { MessageSurface } from "./MessageSurface";

/** Une ligne de travail : une activité, menée par Alfred ou par un autre agent ; ou un agent sans activité à lui. */
interface Unit {
  id: string;
  activity?: PillActivity;
  /** L’autre agent qui la mène ; absent : Alfred. */
  worker?: PillWorker;
}

/** Tout ce qui tourne, l’activité d’Alfred d’abord : c’est elle qui tient la place du bas. */
export function unitsOf(activities: PillActivity[], workers: PillWorker[] = []): Unit[] {
  const others = workers.filter((worker) => worker.id !== ALFRED_AGENT);
  const units: Unit[] = activities.map((activity) => {
    const worker = others.find((one) => one.name === activity.source);
    return { id: activity.id, activity, ...(worker ? { worker } : {}) };
  });
  // Un délégué n’a pas d’activité à lui : son nom se montre quand même.
  const alone = others.filter((worker) => !units.some((unit) => unit.worker?.id === worker.id));
  return [
    ...units.filter((unit) => !unit.worker),
    ...units.filter((unit) => unit.worker),
    ...alone.map((worker) => ({ id: `agent:${worker.id}`, worker })),
  ];
}

/** Un mot de la pastille du haut ; `works` : la phrase « X travaille », qui ne dit rien de plus que le nom. */
function chip({ id, activity, worker }: Unit, works: (name: string) => string, levels?: number[]): FloatingAgent {
  // L’étape « 2/3 · … » dit déjà l’avancement.
  const share =
    activity?.progress !== undefined && !/^\d+\/\d+ /.test(activity.label)
      ? `${Math.round(activity.progress * 100)} %`
      : undefined;
  if (activity && !worker)
    return {
      id,
      name: activity.label,
      sign: activity.kind,
      ...(share ? { note: share } : {}),
      ...(levels?.length ? { levels } : {}),
    };
  const name = worker?.name ?? "";
  const task = activity && activity.label !== works(name) && activity.label !== works("Alfred") ? activity.label : "";
  const note = [task, share].filter(Boolean).join(" · ");
  return {
    id,
    name,
    hue: AGENT_HUE,
    icon: <AgentIcon id={worker?.id ?? ALFRED_AGENT} size={14} />,
    ...(note ? { note } : {}),
    ...(activity ? {} : { isStatic: true }),
  };
}

/** La pastille du haut. Avec celle du bas, seule à lire les niveaux du son : rien d’autre ne suit leurs 10 par seconde. */
function Top({
  units,
  works,
  selectedId,
  onSelect,
}: {
  units: Unit[];
  works: (name: string) => string;
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  const levels = useActivities((state) => state.levels);
  const measured = useActivities((state) => state.view.activities[0]?.id);
  const agents = units.map((unit) =>
    chip(unit, works, unit.id === measured && unit.activity?.kind === "listening" ? levels : undefined),
  );
  return <FloatingAgents agents={agents} selectedId={selectedId} onSelect={onSelect} />;
}

/** L’activité montrée, sur deux lignes, avec ses boutons. */
function Shown({
  unit,
  name,
  labels,
  onAction,
}: {
  unit: Unit & { activity: PillActivity };
  name: string;
  labels: { stop: string; open: string };
  onAction: (id: string, action: string) => void;
}) {
  const { activity, worker } = unit;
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
    actions: [
      ...(activity.stoppable
        ? [{ id: "stop", label: labels.stop, icon: <Square fill="currentColor" aria-hidden="true" /> }]
        : []),
      ...(activity.open ? [{ id: "open", label: labels.open, icon: <ArrowUpRight aria-hidden="true" /> }] : []),
    ],
  };
  return (
    <FloatingPill
      name={worker?.name ?? name}
      state={{
        kind: "activity",
        activity: floating,
        ...(worker ? { icon: <AgentIcon id={worker.id} size={14} />, hue: AGENT_HUE } : {}),
      }}
      onAction={(action) => onAction(activity.id, action)}
      onDismiss={() => void hideActivities().catch((error: unknown) => console.warn("Activités non cachées :", error))}
    />
  );
}

/** Ouvre ou arrête une activité ; rend ce que la pastille doit dire (arrêt refusé), ou `null`. */
async function runAction(id: string, action: string, stopFailed: string): Promise<string | null> {
  if (action === "open") {
    await openActivity(id);
    return null;
  }
  const answer = await stopActivity(id);
  return !answer.stopped || answer.message ? (answer.message ?? stopFailed) : null;
}

const hasActivity = (unit: Unit | undefined): unit is Unit & { activity: PillActivity } => unit?.activity !== undefined;

/** `busy` : une question, la dictée ou une réponse tient la place du bas. */
export function ActivityPill({ busy }: { busy: boolean }) {
  const p = useT().pill;
  const { activities, shown, workers } = useActivities((state) => state.view);
  const notice = useActivities((state) => state.notice);
  const setNotice = useActivities((state) => state.setNotice);
  const [picked, setPicked] = useState<string | null>(null);

  // Cachées (Échap, réglage) : rien. Sans activité, un délégué au travail se montre encore pendant l’échange.
  const visible = shown || (busy && activities.length === 0);
  const units = visible ? unitsOf(activities, workers) : [];
  const chosen = units.find((unit) => unit.id === picked && unit.activity);
  const main = chosen ?? (busy ? undefined : units.find((unit) => unit.activity));
  // Au repos, l’activité montrée quitte le haut et celle d’Alfred prend sa place. Pendant un échange, elle y reste :
  // un second clic la referme.
  const top = busy ? units : units.filter((unit) => unit !== main);

  const stopFailed = p.activities.stopFailed;
  const onAction = (id: string, action: string) =>
    void runAction(id, action, stopFailed).then(
      (message) => setNotice(message),
      (error: unknown) => setNotice(errorMessage(error)),
    );

  return (
    <>
      {top.length > 0 ? (
        <Top
          units={top}
          works={p.work.works}
          selectedId={chosen?.id ?? null}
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
      ) : hasActivity(main) ? (
        <Shown unit={main} name={p.name} labels={p.activities} onAction={onAction} />
      ) : null}
    </>
  );
}

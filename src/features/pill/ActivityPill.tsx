/**
 * Activités en arrière-plan dans la pastille (AP-10, AP-39) : tant qu’au moins une activité tourne, la pastille les
 * montre toutes, une ligne large chacune : signe, libellé, précision, durée, avancement, « Arrêter » et « Ouvrir ». Rien
 * à déplier. Une question, la dictée ou une réponse passent devant ; seule l’écoute d’une réunion reste visible dessous
 * (`listeningOnly`), sauf pendant la dictée et la saisie. Tout vient de socle-ui (`FloatingPill`, état `activity`) ;
 * rien n’est coupé ici, le cœur refuse un libellé trop long.
 */
import { type FloatingActivity, FloatingPill } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { hideActivities, openActivity, type PillActivity, stopActivity, useActivities } from "./activities";
import { useWorkingAgents } from "./agents";
import { MessageSurface } from "./MessageSurface";

/** Une activité du cœur dans la forme de socle-ui. */
function floating(activity: PillActivity, labels: { stop: string; open: string }): FloatingActivity {
  return {
    id: activity.id,
    kind: activity.kind,
    label: activity.label,
    startedAt: activity.startedAt,
    ...(activity.detail ? { detail: activity.detail } : {}),
    ...(activity.progress !== undefined ? { progress: activity.progress } : {}),
    actions: [
      ...(activity.stoppable ? [{ id: "stop", label: labels.stop }] : []),
      ...(activity.open ? [{ id: "open", label: labels.open }] : []),
    ],
  };
}

/** La pastille : seule à lire les niveaux du son, pour que rien d’autre ne se redessine 10 fois par seconde. */
function Activities({
  name,
  activities,
  labels,
  withAgents,
  onAction,
}: {
  name: string;
  activities: PillActivity[];
  labels: { stop: string; open: string };
  /** Les agents au travail, sauf si la surface du dessus les montre déjà. */
  withAgents: boolean;
  onAction: (id: string, action: string) => void;
}) {
  const levels = useActivities((state) => state.levels);
  const agents = useWorkingAgents();
  // Les niveaux sont ceux de l’activité principale, la première.
  const lines = activities.map((activity, index) => {
    const line = floating(activity, labels);
    return index === 0 && activity.kind === "listening" && levels.length > 0 ? { ...line, levels } : line;
  });
  return (
    <FloatingPill
      name={name}
      {...(withAgents ? { agents } : {})}
      state={{ kind: "activity", activities: lines, onActivityAction: onAction }}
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

/** `listeningOnly` : la pastille montre déjà autre chose, seule l’écoute d’une réunion reste visible dessous. */
export function ActivityPill({ listeningOnly = false }: { listeningOnly?: boolean }) {
  const p = useT().pill;
  const activities = useActivities((state) => state.view.activities);
  const shown = useActivities((state) => state.view.shown);
  const notice = useActivities((state) => state.notice);
  const setNotice = useActivities((state) => state.setNotice);

  if (notice)
    return (
      <MessageSurface
        state={{ kind: "ask", message: notice, actions: [{ id: "close", label: p.close }] }}
        title={p.card.failed}
        onAction={() => setNotice(null)}
        onDismiss={() => setNotice(null)}
      />
    );
  const lines = listeningOnly ? activities.filter((activity) => activity.kind === "listening") : activities;
  if (!shown || lines.length === 0) return null;

  const stopFailed = p.activities.stopFailed;
  const onAction = (id: string, action: string) =>
    void runAction(id, action, stopFailed).then(
      (message) => setNotice(message),
      (error: unknown) => setNotice(errorMessage(error)),
    );

  return (
    <Activities
      name={p.name}
      activities={lines}
      labels={p.activities}
      withAgents={!listeningOnly}
      onAction={onAction}
    />
  );
}

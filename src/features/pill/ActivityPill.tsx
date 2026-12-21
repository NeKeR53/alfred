/**
 * Activités en arrière-plan dans la pastille (AP-10) : tant qu’au moins une activité tourne, une pastille compacte
 * montre la principale (signe du genre, flux du son pour l’écoute) et « +n ». Un clic la déplie en liste de toutes
 * les activités, avec « Arrêter » et « Ouvrir ». Une question, la dictée ou une réponse passent devant ; seule
 * l’écoute d’une réunion reste visible dessous (`listeningOnly`), sauf pendant la dictée et la saisie. Tout vient de socle-ui
 * (`FloatingPill` état `activity`, `FloatingActivityList`) ; rien n’est coupé ici, le cœur refuse un libellé trop long.
 */
import { type FloatingActivity, FloatingActivityList, FloatingPill } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { hideActivities, openActivity, type PillActivity, stopActivity, useActivities } from "./activities";
import { MessageSurface } from "./MessageSurface";
import { Workers } from "./Workers";

/** Une activité du cœur dans la forme de socle-ui ; les actions seulement pour la liste dépliée. */
function floating(activity: PillActivity, actions?: { stop: string; open: string }): FloatingActivity {
  return {
    id: activity.id,
    kind: activity.kind,
    label: activity.label,
    startedAt: activity.startedAt,
    ...(activity.detail ? { detail: activity.detail } : {}),
    ...(activity.progress !== undefined ? { progress: activity.progress } : {}),
    ...(actions
      ? {
          actions: [
            ...(activity.stoppable ? [{ id: "stop", label: actions.stop }] : []),
            ...(activity.open ? [{ id: "open", label: actions.open }] : []),
          ],
        }
      : {}),
  };
}

/** La pastille compacte : seule à lire les niveaux du son, pour que rien d’autre ne se redessine 10 fois par seconde. */
function CompactActivity({ name, main, others }: { name: string; main: PillActivity; others: number }) {
  const levels = useActivities((state) => state.levels);
  const setExpanded = useActivities((state) => state.setExpanded);
  const base = floating(main);
  const activity = main.kind === "listening" && levels.length > 0 ? { ...base, levels } : base;
  return (
    <FloatingPill
      name={name}
      state={{ kind: "activity", activity, others, onExpand: () => setExpanded(true) }}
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
  const expanded = useActivities((state) => state.expanded);
  const notice = useActivities((state) => state.notice);
  const setExpanded = useActivities((state) => state.setExpanded);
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
  const main = activities[0];
  if (!shown || !main || (listeningOnly && main.kind !== "listening")) return null;

  const stopFailed = p.activities.stopFailed;
  const onAction = (id: string, action: string) =>
    runAction(id, action, stopFailed).then(
      (message) => setNotice(message),
      (error: unknown) => setNotice(errorMessage(error)),
    );

  return (
    <>
      {listeningOnly ? null : <Workers />}
      {expanded ? (
        <FloatingActivityList
          name={p.name}
          activities={activities.map((activity) => floating(activity, p.activities))}
          onAction={(id, action) => void onAction(id, action)}
          onClose={() => setExpanded(false)}
        />
      ) : (
        <CompactActivity name={p.name} main={main} others={activities.length - 1} />
      )}
    </>
  );
}

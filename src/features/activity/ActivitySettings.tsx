/**
 * Réglages › Modules › Activité : un mini tableau de bord, à la place de la page Activité pour l’utilisateur. Ce qui
 * va, ce qui est en échec avec le geste pour le réparer, et ce qui tourne seul. Les données sont celles du Suivi
 * (`useTracked`) ; seules les actions sans fenêtre ni journal restent (lancer, arrêter, reprendre, mettre en pause,
 * synchroniser, la page du module).
 */
import { Alert, type Setting, type SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { trackActions } from "./actions";
import { counts, statusOf, type Tracked, whenLabel } from "./track";
import { useTracked } from "./useTracked";

const KEPT = new Set(["run", "stop", "resume", "toggle", "sync", "module"]);
const noop = () => {};
const handlers = { openJournal: noop, edit: noop, review: noop, freshness: noop, starting: noop };

function row(item: Tracked): Setting {
  const status = statusOf(item.status);
  return {
    id: item.key,
    type: "item",
    label: item.title,
    description: [item.error ?? `${item.nature} · ${item.where} · ${item.rhythm}`, item.at ? whenLabel(item) : ""]
      .filter(Boolean)
      .join(" · "),
    tags: [{ label: item.statusLabel ?? status.label, tone: status.tone }],
    actions: trackActions(item, handlers).filter((action) => action.id !== undefined && KEPT.has(action.id)),
  };
}

export function useActivitySections(): SettingsSection[] {
  const t = useT().settings.activity;
  const { items, complete, errors } = useTracked();
  const loading = items === undefined && !complete;
  const all = items ?? [];
  const n = counts(all);
  const attention = all.filter((item) => item.status === "fail" || item.status === "review");
  const automatic = all.filter((item) => item.status !== "fail" && item.status !== "review");
  const ok = all.length - n.fail - n.run - n.review;
  return [
    {
      id: "summary",
      description: loading ? undefined : `${t.summary(n.fail, n.run, ok)}.`,
      content: errors.length ? (
        <Alert tone="warning" title={t.readFailed}>
          {errors.join(" ")}
        </Alert>
      ) : undefined,
    },
    {
      id: "attention",
      title: t.attention,
      statusColumn: true,
      isLoading: loading,
      settings: attention.map(row),
      emptyMessage: t.attentionEmpty,
    },
    {
      id: "automatic",
      title: t.automatic,
      statusColumn: true,
      isLoading: loading,
      settings: automatic.map(row),
      emptyMessage: t.automaticEmpty,
    },
  ];
}

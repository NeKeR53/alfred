/**
 * « Automatisations », dans la fiche d’un module : ses planifications et ses webhooks, dans le modèle unique des
 * automatisations (`model.ts`) et avec les mêmes actions que la page Activité (exécuter, mettre en pause, adresse et
 * secret d’un webhook). « Suivre dans Activité » ouvre la page Activité, filtrée sur ce module. Rien quand le module
 * n’a aucune automatisation.
 */
import { Activity } from "lucide-react";
import type { SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { localDateTime } from "../../i18n/format";
import { automationActions } from "../activity/actions";
import { openActivity } from "../activity/open";
import { badgeOf } from "./model";
import { useAutomations } from "./store";

const time = localDateTime({ hour: "2-digit", minute: "2-digit" });
const day = localDateTime({ day: "numeric", month: "short" });

/** « 14:42 » aujourd’hui, « 18 nov., 14:42 » avant. */
function when(iso: string): string {
  const date = new Date(iso);
  return date.toDateString() === new Date().toDateString()
    ? time.format(date)
    : `${day.format(date)}, ${time.format(date)}`;
}

/** Section de la fiche ; `null` sans fiche ouverte (`module` absent) ou sans automatisation. */
export function useAutomationsSection(module: string | undefined): SettingsSection | null {
  const t = useT().automations;
  const { automations, error } = useAutomations(module ?? "");
  if (!module) return null;
  if (!automations)
    return error
      ? {
          id: "automations",
          title: t.title,
          emptyMessage: t.notRead(error),
        }
      : null;
  if (automations.length === 0) return null;
  return {
    id: "automations",
    title: t.title,
    description: t.sectionDescription,
    actions: [
      {
        id: "activity",
        label: t.followInActivity,
        icon: <Activity size={16} aria-hidden="true" />,
        onPress: () => openActivity({ module }),
      },
    ],
    statusColumn: true,
    settings: automations.map((automation) => {
      const badge = badgeOf(automation);
      const last = automation.running
        ? t.running
        : automation.lastRunAt
          ? automation.lastStatus === "error"
            ? t.failedAt(when(automation.lastRunAt))
            : t.succeededAt(when(automation.lastRunAt))
          : t.neverRun;
      return {
        type: "item" as const,
        id: automation.key,
        label: automation.name,
        description: [automation.trigger, automation.problem ?? last].join(" · "),
        tags: [{ label: badge.label, tone: badge.tone }],
        actions: automationActions(automation, {
          openJournal: () => openActivity({ history: automation.journal }),
        }),
      };
    }),
  };
}

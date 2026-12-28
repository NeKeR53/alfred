/**
 * Dans la fiche d’un agent, ses automatisations « Une fois » et « Selon l’agenda » : la prochaine d’abord, les faites
 * repliées en bas. `ProfilePanel.Hours` ne tient qu’une ligne par élément : elles ont leur propre liste.
 */
import { Trash2 } from "lucide-react";
import { Accordion, List, ProfilePanel, useConfirm } from "socle-ui";
import { useT } from "../../../i18n";
import { automationActions } from "../../activity/actions";
import { openActivity, useActivityView } from "../../activity/open";
import type { AutomationItem } from "../../automations/api";
import { fromSpace } from "../../automations/model";
import { byDone, byNext, finishedLine, nextLine } from "../../automations/timed";
import { automationError } from "./automationLine";

export function TimedAutomations({ items }: { items: AutomationItem[] }) {
  const t = useT();
  const words = t.automations.timed;
  const confirm = useConfirm();
  if (!items.length) return null;
  const coming = items.filter((item) => item.status !== "done").sort(byNext);
  const done = items.filter((item) => item.status === "done").sort(byDone);

  const open = (id: string) => {
    openActivity({ tab: "track" });
    useActivityView.getState().set({ editing: `automation:${id}` });
  };
  // La même suppression que partout : confirmée, immédiate, et annulée si le cœur refuse.
  const actions = (id: string) => {
    const item = items.find((known) => known.id === id);
    const removal = item && automationActions(fromSpace(item)).find((action) => action.id === "remove");
    if (typeof removal?.confirm !== "object") return [];
    const { title, message, confirmLabel } = removal.confirm;
    const press = async () => {
      if (await confirm({ title, message: message ?? "", confirmLabel: confirmLabel ?? removal.label, tone: "danger" }))
        await removal.onPress?.();
    };
    return [{ icon: <Trash2 size={14} aria-hidden="true" />, label: removal.label, onPress: () => void press() }];
  };

  return (
    <ProfilePanel.Section title={words.upcoming}>
      {coming.length ? (
        <List
          label={words.upcoming}
          lines="two"
          dividers={false}
          selectionMode="none"
          onAction={(id) => open(String(id))}
          itemActions={(item) => actions(String(item.id))}
          items={coming.map((item) => {
            const automation = fromSpace(item);
            const broken = automationError(automation);
            const second = broken ?? nextLine(item);
            return {
              id: item.id,
              title: automation.trigger,
              subtitle: [second, item.name].filter(Boolean).join(" · "),
              ...(automation.status === "paused" ? { meta: t.agentPanel.paused } : {}),
            };
          })}
        />
      ) : null}
      {done.length ? (
        <Accordion title={words.group}>
          <List
            label={words.group}
            lines="two"
            dividers={false}
            selectionMode="none"
            onAction={(id) => open(String(id))}
            itemActions={(item) => actions(String(item.id))}
            items={done.map((item) => ({
              id: item.id,
              title: item.name,
              subtitle: finishedLine(item),
            }))}
          />
        </Accordion>
      ) : null}
    </ProfilePanel.Section>
  );
}

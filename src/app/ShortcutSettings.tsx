import { MessageSquare, Mic, Pencil, RotateCcw, Search } from "lucide-react";
import type { ReactNode } from "react";
import type { Action } from "socle-ui";
import {
  changedPillShortcuts,
  type PillKeys,
  pillShortcutOwner,
  usePillShortcutSection,
  usePillShortcuts,
} from "../features/pill/shortcutSection";
import { messages, useT } from "../i18n";
import { errorMessage } from "../lib/errors";
import { notify } from "../shell/notifications";
import {
  type CustomShortcuts,
  fixedShortcuts,
  SHORTCUT_IDS,
  SHORTCUTS,
  type ShortcutId,
  shortcutOf,
  shortcutOwner,
  shortcutText,
  useShortcuts,
} from "../shell/shortcuts";
import type { RubricView } from "../shell/types";

const ICONS: Record<ShortcutId, ReactNode> = {
  palette: <Search aria-hidden="true" />,
  newConversation: <MessageSquare aria-hidden="true" />,
  dictation: <Mic aria-hidden="true" />,
  renameConversation: <Pencil aria-hidden="true" />,
};

/** Pose les touches de la fenêtre et de la pastille ; dit si l’une d’elles n’a pas pu l’être. */
async function putKeys(custom: CustomShortcuts, pill: PillKeys, move: (keys: PillKeys) => Promise<void>) {
  const refused = (await Promise.allSettled([useShortcuts.getState().replace(custom), move(pill)])).find(
    (result) => result.status === "rejected",
  );
  if (!refused) return true;
  notify({ title: messages().shortcuts.resetFailed, description: errorMessage(refused.reason), tone: "error" });
  return false;
}

/** « Touches d’origine », tant qu’une touche a été changée. « Annuler » rend celles d’avant. */
function useResetAction({ shortcuts, move }: ReturnType<typeof usePillShortcuts>): Action[] {
  const t = useT();
  const custom = useShortcuts((state) => state.custom);
  const changed = changedPillShortcuts(shortcuts);
  if (!changed.length && !Object.keys(custom).length) return [];
  const keysOf = (field: "shortcut" | "default"): PillKeys =>
    Object.fromEntries(changed.map((id) => [id, shortcuts?.[id][field] ?? ""]));
  return [
    {
      id: "reset",
      label: t.shortcuts.reset,
      icon: <RotateCcw size={16} aria-hidden="true" />,
      onPress: async () => {
        const before = keysOf("shortcut");
        if (!(await putKeys({}, keysOf("default"), move))) return;
        notify({
          title: messages().shortcuts.resetDone,
          tone: "success",
          action: { label: messages().common.undo, run: () => void putKeys(custom, before, move) },
        });
      },
    },
  ];
}

/**
 * Rubrique « Raccourcis » : un clavier dessiné, puis chaque raccourci, changé en appuyant sur les touches (D-463).
 * D’abord ceux de la pastille et de la voix, pris partout sur l’ordinateur (AP-34), puis ceux de la fenêtre d’Alfred,
 * enfin ceux qui ne changent pas. Aucune touche ne sert deux fois.
 */
export function useShortcutsRubric(): RubricView {
  const t = useT();
  const custom = useShortcuts((state) => state.custom);
  const save = useShortcuts((state) => state.set);
  const pill = usePillShortcuts();
  const pillSection = usePillShortcutSection(pill, (wanted) => shortcutOwner(wanted, null, custom));
  const actions = useResetAction(pill);
  return {
    actions,
    sections: [
      { id: "keyboard", settings: [{ id: "keyboard", type: "keyboard", label: t.shortcuts.keyboard }] },
      pillSection,
      {
        id: "shortcuts",
        title: t.shortcuts.title,
        width: "half",
        settings: SHORTCUT_IDS.map((id) => ({
          id,
          type: "shortcut" as const,
          label: shortcutText(id),
          icon: ICONS[id],
          value: shortcutOf(id, custom),
          defaultValue: SHORTCUTS[id].keys,
          usedBy: (wanted: string) =>
            shortcutOwner(wanted, id, custom) ?? pillShortcutOwner(wanted, null, pill.shortcuts),
          onChange: (wanted: string | null) => save(id, wanted),
        })),
      },
      {
        id: "fixed",
        columns: 3,
        settings: fixedShortcuts().map(({ id, keys }) => ({
          id: `fixed-${id}`,
          type: "shortcut" as const,
          label: t.shortcuts.fixed[id],
          value: keys,
        })),
      },
    ],
  };
}

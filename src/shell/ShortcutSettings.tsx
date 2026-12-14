import type { SettingsSection } from "socle-ui";
import { useT } from "../i18n";
import { SHORTCUT_IDS, SHORTCUTS, shortcutOf, shortcutOwner, shortcutText, useShortcuts } from "./shortcuts";

/** Rubrique « Raccourcis » : chaque raccourci se change en appuyant sur les touches (D-463). */
export function useShortcutSections(): SettingsSection[] {
  const t = useT();
  const custom = useShortcuts((state) => state.custom);
  const save = useShortcuts((state) => state.set);
  return [
    {
      id: "shortcuts",
      title: t.shortcuts.title,
      description: t.shortcuts.description,
      settings: SHORTCUT_IDS.map((id) => {
        const { keys } = SHORTCUTS[id];
        const { label, description } = shortcutText(id);
        return {
          id,
          type: "shortcut" as const,
          label,
          ...(description ? { description } : {}),
          value: shortcutOf(id, custom),
          defaultValue: keys,
          usedBy: (wanted: string) => shortcutOwner(wanted, id, custom),
          onChange: (wanted: string | null) => save(id, wanted),
        };
      }),
    },
  ];
}

import type { SettingsSection } from "socle-ui";
import { SHORTCUT_IDS, SHORTCUTS, shortcutOf, shortcutOwner, useShortcuts } from "./shortcuts";

/** Rubrique « Raccourcis » : chaque raccourci se change en appuyant sur les touches (D-463). */
export function useShortcutSections(): SettingsSection[] {
  const custom = useShortcuts((state) => state.custom);
  const save = useShortcuts((state) => state.set);
  return [
    {
      id: "shortcuts",
      title: "Raccourcis clavier",
      description: "Dans Alfred. Cliquez sur un raccourci, puis appuyez sur les touches.",
      settings: SHORTCUT_IDS.map((id) => {
        const { label, description, keys } = SHORTCUTS[id];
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

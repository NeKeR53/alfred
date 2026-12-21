import type { SettingsSection } from "socle-ui";
import { pillShortcutOwner, usePillShortcutSection, usePillShortcuts } from "../features/pill/shortcutSection";
import { useT } from "../i18n";
import { SHORTCUT_IDS, SHORTCUTS, shortcutOf, shortcutOwner, shortcutText, useShortcuts } from "./shortcuts";

/**
 * Rubrique « Raccourcis » : chaque raccourci se change en appuyant sur les touches (D-463). D’abord ceux de la pastille
 * et de la voix, pris partout sur l’ordinateur (AP-34), puis ceux de la fenêtre d’Alfred. Aucune touche ne sert deux fois.
 */
export function useShortcutSections(): SettingsSection[] {
  const t = useT();
  const custom = useShortcuts((state) => state.custom);
  const save = useShortcuts((state) => state.set);
  const pill = usePillShortcuts();
  const pillSection = usePillShortcutSection(pill, (wanted) => shortcutOwner(wanted, null, custom));
  return [
    pillSection,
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
          usedBy: (wanted: string) =>
            shortcutOwner(wanted, id, custom) ?? pillShortcutOwner(wanted, null, pill.shortcuts),
          onChange: (wanted: string | null) => save(id, wanted),
        };
      }),
    },
  ];
}

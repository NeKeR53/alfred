/** Réglages › Système : Alfred sans sa fenêtre, son démarrage, la conversation à la voix, et le profil. */
import type { SettingsSection } from "socle-ui";
import { useBackgroundSections } from "../../background/BackgroundSettings";
import { useProfileSection } from "../../profile/ProfileSettings";

export function useSystemRubric(): SettingsSection[] {
  const background = useBackgroundSections();
  return [...background, useProfileSection()];
}

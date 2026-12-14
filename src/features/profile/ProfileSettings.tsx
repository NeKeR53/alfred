/** Réglages › Général : le profil, Utilisateur ou Créateur, en tête de la rubrique. */
import type { SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { useShell } from "../../shell/store";
import { useProfile } from "./profile";

export function useProfileSection(): SettingsSection {
  const t = useT();
  const profile = useProfile();
  const setProfile = useShell((state) => state.setProfile);
  const m = t.settings.profile;
  return {
    id: "profile",
    title: m.title,
    description: m.description,
    settings: [
      {
        id: "profile",
        type: "choice",
        label: m.title,
        value: profile,
        options: [
          { id: "user", label: m.user, description: m.userDescription },
          { id: "creator", label: m.creator, description: m.creatorDescription },
        ],
        onChange: (value) => {
          if (value === "user" || value === "creator") setProfile(value);
        },
      },
    ],
  };
}

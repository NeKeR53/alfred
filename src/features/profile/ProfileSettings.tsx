/**
 * Réglages › Général : le profil, Utilisateur ou Créateur, en tête de la rubrique. Créateur demande le droit d’écrire
 * dans un marketplace : sans lui, le choix est désactivé et dit pourquoi.
 */
import { ShieldCheck } from "lucide-react";
import type { SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { creationBlocked } from "../../shell/creatorAccess";
import { useShell } from "../../shell/store";
import { useProfile } from "./profile";

export function useProfileSection(): SettingsSection {
  const t = useT();
  const profile = useProfile();
  const setProfile = useShell((state) => state.setProfile);
  const access = useShell((state) => state.creatorAccess);
  const checkAccess = useShell((state) => state.checkCreatorAccess);
  const m = t.settings.profile;
  const allowed = access?.allowed === true;
  // Déjà créateur pendant la première vérification : le choix reste tel quel jusqu’à la réponse.
  const open = allowed || profile === "creator";
  const creatorDescription = open ? m.creatorDescription : (creationBlocked(access, t) ?? m.checking);
  return {
    id: "profile",
    title: m.title,
    description: m.description,
    actions: allowed
      ? undefined
      : [{ id: "recheck", label: m.recheck, icon: <ShieldCheck size={16} aria-hidden="true" />, onPress: checkAccess }],
    settings: [
      {
        id: "profile",
        type: "choice",
        label: m.title,
        value: profile,
        options: [
          { id: "user", label: m.user, description: m.userDescription },
          { id: "creator", label: m.creator, description: creatorDescription, isDisabled: !open },
        ],
        onChange: (value) => {
          if (value === "user" || value === "creator") setProfile(value);
        },
      },
    ],
  };
}

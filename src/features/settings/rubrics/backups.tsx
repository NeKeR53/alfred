/** Réglages › Sauvegardes : celles de l’espace ouvert. */
import type { SettingsSection } from "socle-ui";
import { useShell } from "../../../shell/store";
import { useBackupsSections } from "../../space/BackupsSection";

export function useBackupsRubric(): SettingsSection[] {
  return useBackupsSections(useShell((state) => state.snapshot) ?? null);
}

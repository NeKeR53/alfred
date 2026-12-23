/** Réglages › Sauvegardes : celles de l’espace ouvert. */
import { useShell } from "../../../shell/store";
import type { RubricView } from "../../../shell/types";
import { useBackupsView } from "../../space/BackupsSection";

export function useBackupsRubric(): RubricView {
  return useBackupsView(useShell((state) => state.snapshot) ?? null);
}

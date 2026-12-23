/** Réglages › Skills et Réglages › Comptes : une liste sur toute la rubrique (socle-ui, D-644). */
import type { RubricView } from "../../../shell/types";
import { PluginsRubric } from "../../modules/page/PluginsSettings";

export const useSkillsRubric = (): RubricView => ({ sections: [], content: <PluginsRubric tab="skills" /> });

export const useAccountsRubric = (): RubricView => ({ sections: [], content: <PluginsRubric tab="accounts" /> });

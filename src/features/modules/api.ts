/** Contrat de `modules` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadModulesRubric = () => import("./page/ModulesRubric");
export const loadSkillsTab = () => import("./page/SkillsTab");
export const loadAccountsRubric = () => import("./page/AccountsRubric");
export { KeyValues } from "./lists";
export { accountsToFix } from "./page/accountRows";
export { useModulePage } from "./page/ModuleSettings";
export { cannotInstall } from "./page/ModuleWindow";

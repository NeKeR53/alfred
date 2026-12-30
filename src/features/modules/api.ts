/** Contrat de `modules` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadModulesRubric = () => import("./page/ModulesRubric");
export const loadSkillsTab = () => import("./page/SkillsTab");
export const loadAccountsRubric = () => import("./page/AccountsRubric");
export type { ModuleUpdate } from "./core";
export { KeyValues } from "./lists";
export { templateOfPage, templateOfSection, userPages, userPagesOf } from "./menuApi";
export { moduleHue, moduleTile } from "./moduleTile";
export { accountsToFix } from "./page/accountRows";
export { stateText } from "./page/cliState";
export { useModulePage } from "./page/ModuleSettings";
export { cannotInstall } from "./page/ModuleWindow";
export { openModules, useModulesPage } from "./page/open";
export {
  type Accounts,
  type CatalogEntry,
  countPendingUpdates,
  type GrantedFolder,
  type ModuleCli,
  type ModuleOverview,
  moduleActions,
  useModules,
} from "./store";

/** Contrat de `moduleStore` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */

export { stateText } from "./cliState";
export {
  core,
  coreEvents,
  type DependencyStep,
  type Marketplace,
  type ModuleAccess,
  type ModuleUpdate,
  marketplaceApi,
  type PublishInfo,
  type PublishProblem,
  publishProblems,
  type UpdatePlan,
} from "./core";
export { templateOfPage, templateOfSection, userPages, userPagesOf } from "./menuApi";
export {
  type Accounts,
  type CatalogEntry,
  countPendingUpdates,
  type GrantedFolder,
  type ModuleCli,
  type ModuleOverview,
  moduleActions,
  openModulesHook,
  startModules,
  useModules,
} from "./store";

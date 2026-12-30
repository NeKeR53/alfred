/** Contrat de `aiModels` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadSensesTab = () => import("./SensesTab");
export { configureModule, describeRecommended } from "./configure";
export {
  type AiProviders,
  downloadLocalModel,
  type LearnedModel,
  readLocalModels,
  readModuleProviders,
  readProviders,
  setModuleProvider,
  setProvider,
} from "./core";
export { useModuleAgentSection } from "./moduleAgentSection";
export { useModuleFeaturesSection } from "./moduleFeatures";
export {
  ANY_MODEL,
  harnessSecret,
  moduleSecret,
  type SecretListing,
  secretRefused,
  secrets,
  setSecretModel,
  useSecrets,
} from "./secret";
export { useSecretModelsSection } from "./secretSettings";
export { useWorks } from "./works";

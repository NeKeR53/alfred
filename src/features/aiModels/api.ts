/** Contrat de `aiModels` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadSensesTab = () => import("./SensesTab");
export { configureModule, describeRecommended } from "./configure";
export {
  type AiProviders,
  type AiSetupStep,
  downloadLocalModel,
  type LearnedModel,
  readLocalModels,
  readModuleProviders,
  readProviders,
  setModuleProvider,
  setProvider,
} from "./core";
export { useModuleFeaturesSection } from "./moduleFeatures";
export {
  ANY_MODEL,
  followSecrets,
  harnessSecret,
  modelLabel,
  moduleSecret,
  type SecretListing,
  secretRefused,
  secrets,
  setModuleSecret,
  setSecretModel,
  useSecrets,
} from "./secret";
export { useWorks } from "./works";

/** Contrat de `agentSettings` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadAgentsRubric = () => import("./AgentsRubric");
export const loadAnswerTab = () => import("./AnswerTab");
export { useAgentDefaults } from "./defaults";
export { modelPart, useAgentChoiceRow, useHarnessCatalog } from "./modelChoice";
export { useModuleAgentSection } from "./moduleAgentSection";
export { programCard } from "./programs";
export { useTextEditorSection } from "./textEditor";

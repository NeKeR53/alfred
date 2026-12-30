/** Contrat de `memory` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadMemorySettings = () => import("./MemorySettings");
export { useModuleMemory } from "./moduleMemory";

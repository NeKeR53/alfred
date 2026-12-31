/** Contrat de `memory` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export {
  consolidateMemory,
  core,
  coreEvents,
  forgetMemory,
  MEMORY_CHANGED,
  MEMORY_SCOPE,
  type MemoryModel,
  type MemoryOverview,
  type MemoryPatch,
  type MemoryWeeks,
  onCoreEvent,
  readMemory,
  readMemoryModel,
  readMemoryWeeks,
  updateMemory,
} from "./core";
export { describeMemoryModel } from "./describe";
export { useModuleMemory } from "./moduleMemory";
export { useRememberedFacts } from "./RememberedFacts";

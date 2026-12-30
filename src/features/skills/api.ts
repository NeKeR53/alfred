/** Contrat de `skills` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export { AddSkillsDialog } from "./AddSkillsDialog";
export {
  type ApmMarketplace,
  type ApmStatus,
  type ApmUpdate,
  apmApi,
  heldUpdate,
  keptUpdate,
  majorUpdate,
  needsApproval,
  pendingUpdate,
  startApm,
  useApm,
} from "./apm";
export {
  chooseAndImportSkill,
  createSkillModule,
  importLocalSkill,
  removeSkill,
  SKILL_STATUS,
  type SkillRow,
  skillRows,
  toggleSkill,
} from "./model";
export { installAndActivate, offerRow, skillOffers } from "./offers";
export { type Skill, type SkillCard, type SkillsList, skillsApi, startSkills, useSkills } from "./store";

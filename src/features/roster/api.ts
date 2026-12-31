/** Contrat de `roster` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export { AgentFolders, type FolderDraft, folderLabel, folderNote, useAgentFolders } from "./AgentFolders";
export { AGENT_ICONS, AgentIcon } from "./agentIcon";
export { AgentLogoIcon } from "./agentLogo";
export { automationsOf } from "./automationsOf";
export { AUTONOMIES, type Choice, type Loadable, readSkills, useList } from "./cardChoices";
export { core, coreEvents } from "./core";
export { openAgentCard, openNewAgentCard, useAgentCardRequest } from "./editRequest";
export { guessIcon } from "./iconGuess";
export { drawingData, libraryDrawing } from "./iconLibrary";
export { THEMES, type Theme } from "./iconThemes";
export { markHue } from "./markHue";
export {
  ALFRED_AGENT,
  agentOfConversation,
  BUILDER_AGENT,
  builtInAgents,
  type HarnessTool,
  knownAgents,
  type RosterAgent,
  rosterStore,
  workingAgents,
} from "./store";

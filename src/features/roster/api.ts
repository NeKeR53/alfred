/** Contrat de `roster` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadLateral = () => import("./lateral");
export { type FolderDraft, folderLabel, folderNote, useAgentFolders } from "./AgentFolders";
export { AgentIcon } from "./agentIcon";
export { AgentLogoIcon } from "./agentLogo";
export { automationsOf } from "./automationsOf";
export { AUTONOMIES, readSkills, useList } from "./cardChoices";
export { openAgentCard } from "./editRequest";
export { markHue } from "./markHue";
export { useRosterRubric } from "./RosterSettings";
export { RoutingLine } from "./RoutingLine";
export { placeRouting, type Routing, useAlfredRouting } from "./routing";
export {
  ALFRED_AGENT,
  agentOfConversation,
  BUILDER_AGENT,
  builtInAgents,
  knownAgents,
  type RosterAgent,
  rosterStore,
  workingAgents,
} from "./store";
export { TraceLine } from "./TraceLine";
export { type AgentTrace, placeTraces, tracesStore, useThreadTraces } from "./traces";

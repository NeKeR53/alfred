/** Contrat de `automations` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export { AutomationForm } from "./AutomationForm";
export { letOwnerClaimFirst, openConversation, runsHere } from "./agentRuns";
export { type AutomationItem, type AutomationsList, saveAutomation } from "./core";
export {
  type Automation,
  curlCommand,
  fromSpace,
  remove,
  rotateSecret,
  runNow,
  secretOf,
  setEnabled,
  stopRun,
} from "./model";
export { automationsStore, unify } from "./store";
export { markFailuresSeen, resumeWithAgent } from "./supervision";
export { byDone, byNext, finishedLine, isTimed, nextLine } from "./timed";

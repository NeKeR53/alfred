/** Contrat de `agent` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadOneShot = () => import("./oneShot");
export { actionOf, conversationLabel, isAgentConversation, noteDeclared } from "./agentLabel";
export { isBackgroundWork, workAgent } from "./backgroundWork";
export { stopEntrusted } from "./delegation";
export { setComposerDraft, useComposerDrafts } from "./drafts";
export { effortLabel } from "./effort";
export {
  type Autonomy,
  type HarnessModel,
  knownModels,
  listModels,
  type PlanStep,
  type Provider,
  usableProvider,
  useInstalledProviders,
} from "./harness";
export { ALL_PROVIDERS, checkHarnesses, type Probe, useHarnesses } from "./harness/installed";
export { PROVIDER_LABEL } from "./harness/types";
export { imageFromLink } from "./lib/agentFileLinks";
export { isLocalImageReference, loadConversationImage } from "./lib/chatImages";
export { formatDateTimeShort } from "./lib/delivery";
export {
  AUTOMATION_TURN,
  aboutTurn,
  type Conversation,
  type ConversationHeader,
  type ConversationRuntime,
  hasRunningWork,
  LATERAL_TURN,
  lastAssistantText,
  MAX_QUEUED_MESSAGES,
  markedText,
  type PastedContext,
  PILL_TURN,
  requestTurn,
  splitReport,
  splitSubject,
  type Turn,
  type UserMessage,
} from "./model";
export { type ImposedAgent, setImposedAgent, useModuleAgentConsents, widens } from "./moduleAgent";
export { moduleOf, moduleRule, useModuleModels } from "./moduleModel";
export { loadPageChoice } from "./pageChoices";
export { declaredModel, modelSummary, moduleModelOf, pageAgentModelOf } from "./pageModel";
export {
  type ModelChoice,
  modelOptionLabel,
  type ShownModels,
  shownModelsOf,
  useAgentPreferences,
  useHarnessCatalog,
  usePreferences,
} from "./panel/agentPreferences";
export { type AgentDefaults, isViewed, useAgents, waitForTurn } from "./store";
export { conversationState } from "./summary";
export { sessionHoursOf, threadOf } from "./thread";
export { ensureThread, openThread, runAutonomy } from "./threadActions";
export { LoadedImage } from "./transcript/LoadedImage";
export { noteUserWords, sendUserMessage } from "./userWords";

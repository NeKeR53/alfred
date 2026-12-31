/** Contrat de `agent` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadNotebookModal = () => import("./panel/NotebookModal");
export const loadOneShot = () => import("./structuredCall");
export { actionOf, conversationLabel, isAgentConversation, noteDeclared } from "./agentLabel";
export { appliedAutonomy } from "./autonomy";
export { isBackgroundWork, workAgent } from "./backgroundWork";
export { useConversationTasks } from "./ConversationList";
export { openFileTab, toggleAgentProfile, useAgentProfileOpen, useShownFile } from "./conversationViews";
export { core, coreEvents } from "./core";
export { setComposerDraft, useComposerDrafts } from "./drafts";
export { effortLabel } from "./effort";
export { stopEntrusted } from "./entrusted";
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
export { imageFileType, isLocalImageReference, loadConversationImage } from "./lib/chatImages";
export { conversationFileName, conversationFilePath } from "./lib/conversationFileKinds";
export { formatDateTimeShort } from "./lib/delivery";
export { useMinute } from "./minute";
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
export { listedConversations } from "./pageOrigin";
export {
  type AgentPanelData,
  agentPanelStore,
  type ExchangeKind,
  failed,
  sandboxOf,
  sessionFill,
  value,
} from "./panel/agentPanelData";
export {
  type ModelChoice,
  modelNameOf,
  modelOptionLabel,
  type ShownModels,
  shownModelsOf,
  useAgentPreferences,
  useHarnessCatalog,
  usePreferences,
} from "./panel/agentPreferences";
export { ruleBlocks, withRules } from "./panel/cardRules";
export { exchangeKindLabel, exchangeStatus, exchangeStatusLabel, isOpenMission } from "./panel/exchanges";
export { Unread } from "./panel/Unread";
export type { RunningPassage } from "./slots";
export { stopPassage, told } from "./stopWork";
export { type AgentDefaults, isViewed, useAgents, waitForTurn } from "./store";
export { type ConversationState, conversationState } from "./summary";
export { sessionHoursOf, threadOf } from "./thread";
export { alfredAutonomy, ensureThread, openThread, runAutonomy } from "./threadActions";
export { LoadedImage, useLoadedImages } from "./transcript/LoadedImage";
export { latestFiles, latestFilesUntil } from "./transcript/turnFiles";
export { noteUserWords, sendUserMessage } from "./userWords";
export { useWatches, WatchModal } from "./watchViews";

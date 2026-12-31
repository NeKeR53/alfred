/**
 * Pont entre une page (ou une fonction) et Alfred. Le cadre isolé n’a ni réseau ni accès au disque : tout passe
 * par ces appels, que la coquille autorise ou refuse selon les accès accordés par l’utilisateur.
 *
 * La référence d’usage est `docs/alfred/SDK.md` dans l’espace.
 */

export type {
  AgentStartOptions,
  AgentWatchOptions,
  DecideLearnedOptions,
  DecideManyOptions,
  DecideOptions,
  Decision,
  DecisionAnswer,
  DecisionChoice,
  DecisionPreset,
  DecisionQuestion,
  Decisions,
  DecisionText,
  LearnedDecision,
  LearnedDecisionInfo,
  OneShotOptions,
} from "./ai";
export { ai } from "./ai";
export type { AsyncState } from "./async";
export { pressTopBarPrimary, refreshPage, useAsync } from "./async";
export { AlfredSdkError, emitToShell, onShellEvent, request } from "./bridge";
export type { ChannelEvent, ChannelRead, ChannelState } from "./channels";
export { channels, useChannel } from "./channels";
export type {
  ClientChannel,
  ClientDownload,
  ClientDownloadRequest,
  ClientInstance,
  ClientOptions,
  ClientParams,
  ClientRequest,
  ClientResponse,
  ClientTransferRequest,
  MultipartPart,
  TemporaryDownload,
} from "./clients";
export { client } from "./clients";
export type { CommandResult } from "./commands";
export { commands } from "./commands";
export type { SqlValue } from "./db";
export { db } from "./db";
export type { DocumentBlock, DocumentSlide, ExtractedText, OcrLine, VisionReply } from "./documents";
export { documents, vision } from "./documents";
export type { FileDrop, FileDropOptions, FileInfo } from "./files";
export { files, useFileDrop } from "./files";
export type { Folder, FolderEntry } from "./folders";
export { folders } from "./folders";
export type { CliOptions, CliResult } from "./functions";
export { cli, functions } from "./functions";
export type { GitBranch, GitCommit, GitFileStatus, GitStatus, GitTag } from "./git";
export { git } from "./git";
export type { Change, ModuleEvent } from "./history";
export { events, history } from "./history";
export type { Job, JobStatus, JobStep } from "./jobs";
export { automations, jobs } from "./jobs";
export type {
  KnownVoice,
  MeetingDetail,
  MeetingEvent,
  MeetingHit,
  MeetingInfo,
  MeetingLevel,
  MeetingModels,
  MeetingProposal,
  MeetingSettings,
  MeetingWatch,
  VoiceSample,
} from "./meetings";
export { meetings, playVoiceSample, useMeetingsLive } from "./meetings";
export type { MemoryFile, MemoryFileResult, MemoryNote } from "./memory";
export { memory } from "./memory";
export type {
  BadgeOptions,
  MenuEntry,
  MenuEntryAction,
  MenuEntryActionEvent,
  MenuEntryColor,
  MenuEntryStatus,
  MenuSection,
  MenuTarget,
  MenuZoneOptions,
} from "./menu";
export { badge, menu, useMenuEntryAction } from "./menu";
export type { NotificationAction, NotifyOptions, OpenedView, PageContext, ViewOptions, WindowOptions } from "./page";
export { shell, usePageContext, usePeerMessage, views } from "./page";
export { conversation, initPageState, useConversationView, usePageState, useSelection } from "./pageState";
export type {
  PythonCallOptions,
  PythonChannelState,
  PythonObject,
  PythonObjectState,
  PythonProgress,
  PythonRun,
  PythonStatus,
} from "./python";
export { isPythonObjectLost, python, usePythonChannel, usePythonObject } from "./python";
export type { SearchOptions, SearchResult } from "./search";
export { search, semantic } from "./search";
export type { EnvEntry } from "./secrets";
export { SECRET_REF_PREFIX, secrets } from "./secrets";
export type { AlfredState, AlfredStateOptions } from "./state";
export { announceChange, sameValue, states, useAlfredState } from "./state";
export type { TerminalLink } from "./terminal";
export { useTerminalConnection } from "./terminal";
export type {
  FrameConfirmOptions,
  TopBarAction,
  TopBarActionDescriptor,
  TopBarSearch,
  TopBarSearchHandle,
  TopBarSearchOptions,
} from "./topBar";
export {
  declareTopBarActions,
  declareTopBarSearch,
  describeTopBarActions,
  isExampleMode,
  notifyActionError,
  runTopBarAction,
  setFrameConfirm,
  useTopBarActions,
  useTopBarSearch,
  useTopBarSummary,
} from "./topBar";
export { voice } from "./voice";

// --- Recherche de la barre du haut -----------------------------------------------------------------------------

export { loadOffice, loadPdf, loadTerminal } from "./engines";
export { matchesSearch, searchTerms } from "./textSearch";

// --- Conversations d’agent placées dans une page -----------------------------------------------------------------

export {
  AgentConversation,
  AgentConversationList,
  type AgentSpec,
  agents,
  type ConversationDocument,
  type PageConversation,
  type SlotHeight,
  useAgentConversations,
  useDocumentConversation,
} from "./agentSlots";

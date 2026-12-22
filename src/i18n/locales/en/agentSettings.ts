import type { agentSettings as reference } from "../fr/agentSettings";

/** Libellés de la rubrique `agentSettings` en anglais. Mêmes clés et arguments que `../fr/agentSettings.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const agentSettings: typeof reference = {
  autonomyLevels: {
    ask: {
      label: "Ask outside its folders",
      description:
        "The agent reads and writes without asking in the workspace folder and in the working folder. It shows you a consent card to run a command, write elsewhere or access the network. The functions of your modules, sending included, run without a card.",
    },
    auto: {
      label: "Never ask",
      description: "The agent never asks: commands, writes and network, wherever it is allowed.",
    },
    strict: {
      label: "Always ask",
      description: "The agent asks for your consent before every write and every command, even in the workspace.",
    },
  },
  sessions: {
    title: "Agent sessions",
    description:
      "Each agent keeps a single thread with you. Behind it, the agent starts a fresh session when the last exchange is old, with its summaries and its memory.",
    after: "New session after",
    afterDescription: "Time without an exchange after which the agent does not resume the old session.",
    hours: (count: number) => `${count} h`,
    byDefault: (label: string) => `${label} (default)`,
  },
  editor: {
    missingCommand: "Enter the command that starts the editor.",
    missingPlaceholder: (placeholder: string) => `Add ${placeholder} to pass the folder to the editor.`,
    unclosedQuote: "Close the quotes in the editor command.",
    title: "Text editor",
    description: "Opens the working folder of a conversation from the Agent page bar.",
    enable: "Turn on the text editor",
    command: "Launch command",
    commandDescription: (placeholder: string) =>
      `Insert ${placeholder} where the folder must be passed. Quotes are needed if the path contains spaces.`,
  },
  harness: {
    checking: "Checking…",
    unknown: "Unknown status",
    checkFailed: (label: string, error: string) => `The status of ${label} could not be checked: ${error}`,
    notInstalled: "Not installed",
    notInstalledDescription: (label: string) =>
      `Not found on this computer. Install ${label}, then sign in from a terminal; Alfred detects it at the next check.`,
    notLoggedIn: "Not signed in",
    notLoggedInDescription: (label: string) => `Sign in to ${label} in a terminal so Alfred can use it.`,
    loggedIn: "Signed in",
    installed: "Installed",
  },
  model: {
    notSecret: "Not a secret model: mark it in Settings → AI models.",
    notInstalled: (label: string) => `${label} (not installed)`,
    default: "Default model",
    list: "Model list",
    label: "Model",
    chooseShown: "Choose shown models…",
    listUnavailable: (error: string) =>
      `Model list unavailable: ${error} Check that the harness is installed and signed in.`,
  },
  effort: { label: "Reasoning", default: "Default reasoning" },
  shownModels: {
    title: (provider: string) => `${provider} models`,
    description: (shown: number, total: number) =>
      `${shown} of ${total} shown. A hidden model stays usable if it is already chosen.`,
    search: (provider: string) => `${provider} models`,
    defaultReasoning: "default reasoning",
    emptyTitle: "No models found",
    emptyDescription: "Change your search.",
    showAll: "Show all",
    hideAll: "Hide all",
  },
  shownCount: (shown: number, total: number) => `${shown} of ${total} ${plural(total, "model", "models")} shown`,
  chooseShownOf: (provider: string) => `Choose shown models for ${provider}`,
  harnesses: "Harnesses",
  harnessesDescription:
    "The programs that run your agents: Claude Code, Codex, OpenCode. Installation and sign-in happen in a terminal.",
  checkAgain: "Check harnesses again",
  noAgentTitle: "No harness installed",
  noAgentDescription:
    "Install Claude Code, Codex or OpenCode on this computer, then sign in from a terminal. Then check again: the harness will appear here and in the menu.",
  notSaved: "The agent setting was not saved",
  defaults: "Defaults",
  defaultsDescription: "The starting model and reasoning. Each conversation can change them.",
  conversations: "Conversations",
  conversationsDescription: "The harness and model that answer when you open a conversation.",
  titling: "Conversation titles",
  titlingDescription: "The model that gives each conversation a title.",
  pageModel: "Pages and functions",
  pageModelDescription: "To summarize, sort or write from your pages and functions.",
  sameAsConversations: "Same as conversations",
  autonomy: "Autonomy",
  autonomyDefault: "Default autonomy",
  autonomyDescription: "What the agent can do without asking you. Each conversation can change it.",
  archived: {
    title: "Archived conversations",
    titleWithCount: (count: number) => `Archived conversations · ${count}`,
    actionFailed: "The action failed.",
    restored: "Conversation restored",
    restoredDescription: (title: string) => `${title} is back on the Agent page.`,
    deleteTitle: (title: string) => `Delete “${title}” permanently?`,
    deleteMessage:
      "Its transcript and exchange files are erased and cannot be restored. What the agent created in the workspace stays in place.",
    deleteConfirm: "Delete permanently",
    deleted: "Conversation deleted",
    deletedAll: "Conversations deleted",
    deletedCount: (count: number) => `${count} ${plural(count, "conversation", "conversations")} erased.`,
    description: "Hidden from the Agent page, without erasing anything. Unarchiving puts them back in the list.",
    deleteAll: "Delete all",
    deleteAllTitle: (count: number) => `Delete the ${count} archived conversations?`,
    deleteAllMessage:
      "Their transcripts and exchange files are erased and cannot be restored. What the agents created in the workspace stays in place.",
    empty: "No archived conversations. Archive a conversation from the Agent page.",
    subtitle: (provider: string, date: string) => `${provider} · archived on ${date}`,
    unarchive: (title: string) => `Unarchive ${title}`,
    deleteOne: (title: string) => `Delete ${title} permanently`,
  },
};

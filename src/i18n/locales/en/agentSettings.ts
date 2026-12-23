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
  /** Une fenêtre sans aucun modèle coché. */
  keepOneModel: "Keep at least one model",
  readsSecrets: "Can read secret data",
  readsSecretsWith: (names: string) => `Can read secret data: ${names}`,
  answers: "To answer you",
  titles: "To give a title",
  forModules: "For your modules",
  /** Ce qu’un agent fait sans demander. */
  rights: {
    title: "A new agent is",
    description: "Alfred too, and every agent that follows Alfred.",
    strict: "Asks for everything",
    ask: "Free in its folders",
    auto: "Free everywhere",
  },
  pause: "It starts afresh, with its memory, after a break of",
  hours: (count: number) => `${count} h`,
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
  model: {
    notSecret: "Not a secret model: mark it in Settings › Models.",
    notInstalled: (label: string) => `${label} (not installed)`,
    default: "Default model",
    list: "Model list",
    label: "Model",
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
  checkAgain: "Check harnesses again",
  notSaved: "The agent setting was not saved",
  sameAsConversations: "Same as conversations",
  archived: {
    resume: "Resume",
    title: "Archived conversations",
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
    deleteAll: "Delete all",
    deleteAllTitle: (count: number) => `Delete the ${count} archived conversations?`,
    deleteAllMessage:
      "Their transcripts and exchange files are erased and cannot be restored. What the agents created in the workspace stays in place.",
  },
};

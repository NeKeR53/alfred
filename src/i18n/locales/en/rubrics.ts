import type { rubrics as reference } from "../fr/rubrics";

/** Settings rubrics in English. Same keys and arguments as `../fr/rubrics.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const rubrics: typeof reference = {
  groups: {
    you: "You",
    space: "This workspace",
    assistant: "Assistant",
    extensions: "Extensions",
    advanced: "Advanced",
  },
  labels: {
    start: "Get started",
    appearance: "Appearance",
    menu: "Left menu",
    shortcuts: "Shortcuts",
    voice: "Voice and dictation",
    background: "Background",
    spaces: "Workspaces",
    backups: "Backups",
    transfer: "Export and import",
    activity: "Activity",
    agents: "Agent",
    conversations: "Conversations",
    aiModels: "AI models",
    memory: "Memory",
    access: "Access and privacy",
    modules: "Modules",
    marketplaces: "Marketplaces",
    skills: "Skills",
    accounts: "Accounts and keys",
    history: "Settings history",
    modelSource: "Model source",
    textEditor: "Text editor",
    themes: "Custom themes",
    profile: "Creator profile",
    diagnostic: "Diagnostics",
  },
  status: {
    spaceOpen: (name: string) => `“${name}” is open`,
    noSpace: "No workspace open",
    backedUpHere: (when: string) => `Last backup: ${when}, on this computer only`,
    backedUpTwice: (when: string) => `Last backup: ${when}, with a copy in another folder`,
    noBackup: "No backup yet",
    aiReady: (ready: number, total: number) =>
      `${ready} ${plural(ready, "function ready", "functions ready")} out of ${total}`,
    modules: (installed: number, waiting: number) =>
      waiting > 0
        ? `${installed} ${plural(installed, "module installed", "modules installed")}, ${waiting} ${plural(waiting, "needs", "need")} attention`
        : `${installed} ${plural(installed, "module installed", "modules installed")}, all ready`,
    noModule: "No module installed",
  },
  start: {
    waiting: "What needs your attention",
    waitingEmpty: "Nothing needs your attention.",
    readFailed: "The modules could not be read",
    loading: "Reading Alfred’s state",
    space: "Choose your workspace",
    spaceDone: (name: string) => `“${name}” is open. It keeps your modules, your pages and your history.`,
    spaceTodo: "A workspace is a folder that keeps your modules and your pages.",
    spaceAction: "See workspaces",
    agent: "Connect an agent",
    agentTodo: "Install Claude Code, Codex or OpenCode: the agent answers in the Agent page.",
    agentDone: (names: string, count: number) => `${names} ${plural(count, "answers", "answer")} in the Agent page.`,
    agentAction: "See the agent",
    ai: "Choose where AI runs",
    aiTodo: "On this computer, private and free, or through an online service, more powerful.",
    aiDoneLocal: "AI runs on this computer.",
    aiDoneOnline: (host: string) => `AI goes through ${host}.`,
    aiAction: "See the models",
    module: "Install a first module",
    moduleTodo: "A module adds pages and functions: a task tracker, your notes, your meetings.",
    moduleDone: (count: number) =>
      `${count} ${plural(count, "module installed", "modules installed")} in this workspace.`,
    moduleAction: "Browse modules",
    accounts: "Test your accounts",
    accountsTodo: (count: number) =>
      `${count} ${plural(count, "account is not ready yet", "accounts are not ready yet")}. Alfred tests an account before using it.`,
    accountsDone: "All your accounts are tested and ready.",
    accountsAction: "See accounts",
    backups: "Keep your backups safe",
    backupsTodo:
      "Alfred copies your data every day on this computer. Add a copy on an external drive or a synced folder.",
    backupsDone: (folder: string) => `A copy of your data also goes to “${folder}”.`,
    backupsAction: "Choose a folder…",
    unreadable: (detail: string) => `This state could not be read: ${detail}`,
  },
  spaces: {
    yours: "Your workspaces",
    leave: "Leave this workspace",
    welcome: "See the welcome again",
    welcomeDescription: "The first-launch tour, to show it to someone.",
    closeNamed: (name: string) => `Close “${name}”`,
  },
  backups: {
    setting: "Setting",
    list: (name: string) => `Backups of “${name}”`,
    toDo: "To do",
    copyIn: (folder: string) => `A copy also goes to “${folder}”.`,
    copyNone: "No folder chosen. An external drive or a synced folder protects you from a failure.",
  },
  transfer: {
    title: "A module’s data",
    export: "Export a module’s data",
    exportDescription: "A file with its tables and files, for another computer or another workspace.",
    import: "Import data",
    importDescription: "Replaces a module’s data with the data of an exported file.",
    none: "No module in this workspace.",
  },
  ai: {
    place: "Space on this computer",
  },
  background: {
    keepOnClose: "Keep Alfred in the background when I close the window",
    keepOnCloseDescription:
      "The window hides and Alfred keeps working. Its icon, near the clock, opens it again; “Quit Alfred” stops it.",
    launchAtLogin: "Open Alfred when I log in",
    launchAtLoginDescription: "Alfred starts hidden: only its icon appears, near the clock.",
    notRead: "Background settings not read",
    loginNotRead: "Launch at login not read",
  },
  diagnostic: {
    monitor: "Performance monitor",
    monitorDescription: "Measures what slows the display down. It also opens with Ctrl+K.",
    open: "Open",
  },
  modules: {
    installed: "Installed",
    discover: "To discover in your marketplaces",
    discoverEmpty: "Your marketplaces offer no other module.",
    installedEmpty: "No module installed from a marketplace.",
    describe: (version: string, marketplace: string) =>
      [version ? `version ${version}` : "", marketplace ? `marketplace ${marketplace}` : ""]
        .filter(Boolean)
        .join(" · "),
    stepsLeft: (left: number) => `${left} ${plural(left, "step to finish", "steps to finish")}`,
    resume: "Resume setup",
    settings: "Module settings",
    details: (name: string) => `See ${name}’s details`,
  },
};

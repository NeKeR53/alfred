import type { navigationSettings as reference } from "../fr/navigationSettings";

/** Libellés de la rubrique `navigationSettings` en anglais. Mêmes clés et arguments que `../fr/navigationSettings.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const navigationSettings: typeof reference = {
  moduleDisabled: (name: string) => `Module ${name} turned off`,
  hidden: "Hidden",
  readOnly: "Read-only",
  openModule: (name: string) => `Open the ${name} module card`,
  show: (subject: string) => `Show ${subject}`,
  hide: (subject: string) => `Hide ${subject}`,
  moveUp: (subject: string) => `Move ${subject} up`,
  moveDown: (subject: string) => `Move ${subject} down`,
  rename: (subject: string) => `Rename ${subject}`,
  history: (subject: string) => `History of ${subject}`,
  pageSubject: (title: string) => `the page ${title}`,
  sectionSubject: (label: string) => `the section ${label}`,
  renameSectionTitle: (label: string) => `Rename the section “${label}”`,
  renamePageTitle: (label: string) => `Rename the page “${label}”`,
  renameSubmit: "Rename",
  name: "Name",
  tabCount: (count: number) => `${count} ${plural(count, "tab", "tabs")}`,
  sectionsTitle: "Menu sections",
  sectionsDescription:
    "The order and names of the sections in the left menu. Pages are turned on from their module card (Modules).",
  sectionsEmpty: "No sections. Ask the agent to create a page.",
  tabsTitle: (label: string) => `Tabs of “${label}”`,
  settingsPagesTitle: "Settings pages",
  settingsPagesDescription: "Workspace pages placed in Settings, after the built-in sections.",
  settingsPagesEmpty: "No pages.",
  pageHistory: {
    change: "Change",
    date: "Date",
    undoTitle: "Go back to the version before this commit?",
    undoMessage: (message: string) =>
      `The page gets back the content it had before “${message}”. What its file received since then is replaced. Other files do not change, and nothing is committed.`,
    undoConfirm: "Go back to this version",
    undoCancel: "Keep",
    undone: "Previous version restored",
    latest: " · latest",
    title: (title: string) => `History of “${title}”`,
    description: (file: string) => `${file} · commits from your git repository; Alfred does not create any`,
    readFailed: "The history could not be read",
    emptyTitle: "No commits for this page",
    emptyDescription: "Its changes appear here once they are committed to the workspace git repository.",
    tableLabel: (title: string) => `Changes to ${title}`,
    undo: "Go back to the previous version",
  },
};

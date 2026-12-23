import type { navigationSettings as reference } from "../fr/navigationSettings";

/** Libellés de la rubrique `navigationSettings` en anglais. Mêmes clés et arguments que `../fr/navigationSettings.ts`. */

export const navigationSettings: typeof reference = {
  moduleDisabled: (name: string) => `Module ${name} turned off`,
  openModule: (name: string) => `Open the ${name} module card`,
  tabsTitle: (label: string) => `Tabs of “${label}”`,
  show: (name: string) => `Put ${name} back in the menu`,
  hide: (name: string) => `Hide ${name}`,
  nameOf: (name: string) => `Name of ${name}`,
  iconOf: (name: string) => `Change the icon of ${name}`,
  openTabs: (name: string) => `Show the tabs of ${name}`,
  closeTabs: (name: string) => `Fold the tabs of ${name}`,
  shownTitle: "In the menu",
  hiddenTitle: "Hidden",
  nothingHidden: "Nothing is hidden.",
  allHidden: "All your pages are hidden.",
  empty: "The menu fills up with your modules",
  chooseModule: "Choose a module",
  inSettings: "In Settings",
  pageHistory: {
    change: "Change",
    date: "Date",
    undoTitle: "Go back to the version before this change?",
    undoMessage: (message: string) =>
      `The page gets back the content it had before “${message}”. What its file received since is replaced. Other files do not change.`,
    undoConfirm: "Go back to this version",
    undoCancel: "Keep",
    undone: "Previous version restored",
    latest: " · latest",
    title: (title: string) => `History of “${title}”`,
    description: (file: string) => `${file} · versions saved in the workspace history`,
    readFailed: "The history could not be read",
    emptyTitle: "No saved version for this page",
    emptyDescription: "Its changes appear here once saved in the workspace history.",
    tableLabel: (title: string) => `Changes to ${title}`,
    undo: "Go back to the previous version",
  },
};

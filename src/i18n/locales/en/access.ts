import type { access as reference } from "../fr/access";

/** Libellés de la rubrique `access` en anglais. Mêmes clés et arguments que `../fr/access.ts`. */
export const access: typeof reference = {
  columns: { access: "Access", since: "Since" },
  revokeTitle: (who: string, what: string) => `Remove access for ${who} to ${what}?`,
  revokeMessage: "Next time it is used, Alfred will ask for your consent again before allowing it.",
  revokeConfirm: "Remove",
  revoked: "Access removed",
  notRevoked: "The access was not removed",
  revoke: "Remove access",
  grantsTitle: "Granted access",
  grantsDescription:
    "When a page or a function wants to use a client or a function of another module, Alfred asks for your consent once, then remembers it.",
  grantsReadFailed: "The granted access could not be read",
  grantsLoading: "Loading access…",
  grantsEmptyTitle: "No access granted",
  grantsEmptyDescription: "No page has asked for access to a client or a function of another module yet.",
  foldersTitle: "Computer folders",
  foldersDescription:
    "Folders on your computer that modules can read, change and manage with Git. Access can be removed here or in the module card.",
  foldersReadFailed: "The folders could not be read",
  foldersLoading: "Loading folders…",
  foldersEmpty: "No computer folder is granted to a module.",
  folderDescription: (path: string, module: string, byAgent: boolean, date: string) =>
    `${path} · module ${module} · granted${byAgent ? " by the agent" : ""} on ${date}`,
  revokeFolder: (label: string) => `Remove access to ${label}`,
  revokeFolderTitle: (label: string) => `Remove access to “${label}”?`,
  revokeFolderMessage: (module: string, path: string) =>
    `${module} will no longer be able to read or change ${path}. The files stay on your computer.`,
  noSpaceTitle: "No workspace open",
  noSpaceDescription: "Access belongs to a workspace: open one from the Alfred home screen.",
};

import type { access as reference } from "../fr/access";

/** Libellés de la rubrique `access` en anglais. Mêmes clés et arguments que `../fr/access.ts`. */
export const access: typeof reference = {
  list: "What each module can touch",
  none: "No module touches your folders or your accounts.",
  readsAndWrites: "reads and writes",
  removed: (module: string, what: string) => `${module} no longer touches “${what}”`,
  notRestored: "The access was not restored",
  notRevoked: "The access was not removed",
  grantsTitle: "Granted access",
  grantsReadFailed: "The granted access could not be read",
  grantsLoading: "Loading access…",
  foldersTitle: "Computer folders",
  foldersReadFailed: "The folders could not be read",
  noSpaceTitle: "No workspace open",
  noSpaceDescription: "Access belongs to a workspace: open one from the Alfred home screen.",
};

import type { access as reference } from "../fr/access";

/** Libellés de la rubrique `access` en allemand. Mêmes clés et arguments que `../fr/access.ts`. */
export const access: typeof reference = {
  columns: { access: "Zugriff", since: "Seit" },
  revokeTitle: (who: string, what: string) => `Zugriff von ${who} auf ${what} entziehen?`,
  revokeMessage: "Bei der nächsten Nutzung fragt Alfred Sie erneut um Ihre Zustimmung, bevor er es zulässt.",
  revokeConfirm: "Entziehen",
  revoked: "Zugriff entzogen",
  notRevoked: "Der Zugriff wurde nicht entzogen",
  revoke: "Zugriff entziehen",
  grantsTitle: "Erteilte Zugriffe",
  grantsDescription:
    "Wenn eine Seite oder Funktion ein Konto oder eine Funktion eines anderen Moduls nutzen will, fragt Alfred einmal nach Ihrer Zustimmung und merkt sie sich.",
  grantsReadFailed: "Die erteilten Zugriffe konnten nicht gelesen werden",
  grantsLoading: "Zugriffe werden geladen…",
  grantsEmptyTitle: "Kein Zugriff erteilt",
  grantsEmptyDescription:
    "Noch keine Seite hat Zugriff auf ein Konto oder eine Funktion eines anderen Moduls angefragt.",
  foldersTitle: "Ordner des Computers",
  foldersDescription:
    "Die Ordner Ihres Computers, die Module lesen und ändern dürfen. Ein Zugriff wird hier oder in der Modulkarte entzogen.",
  foldersReadFailed: "Die Ordner konnten nicht gelesen werden",
  foldersLoading: "Ordner werden geladen…",
  foldersEmpty: "Kein Ordner des Computers ist einem Modul freigegeben.",
  folderDescription: (path: string, module: string, byAgent: boolean, date: string) =>
    `${path} · Modul ${module} · freigegeben${byAgent ? " durch den Agenten" : ""} am ${date}`,
  revokeFolder: (label: string) => `Zugriff auf ${label} entziehen`,
  revokeFolderTitle: (label: string) => `Zugriff auf „${label}“ entziehen?`,
  revokeFolderMessage: (module: string, path: string) =>
    `${module} kann ${path} nicht mehr lesen oder ändern. Die Dateien bleiben auf Ihrem Computer.`,
  noSpaceTitle: "Kein Arbeitsbereich geöffnet",
  noSpaceDescription: "Zugriffe gehören zu einem Arbeitsbereich: Öffnen Sie einen über den Startbildschirm von Alfred.",
};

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
    "Wenn eine Seite oder eine Funktion einen Client oder die Funktion eines anderen Moduls nutzen will, fragt Alfred Sie einmal um Zustimmung und merkt sie sich dann.",
  grantsReadFailed: "Die erteilten Zugriffe konnten nicht gelesen werden",
  grantsLoading: "Zugriffe werden geladen…",
  grantsEmptyTitle: "Kein Zugriff erteilt",
  grantsEmptyDescription:
    "Noch keine Seite hat Zugriff auf einen Client oder eine Funktion eines anderen Moduls angefragt.",
  foldersTitle: "Ordner des Computers",
  foldersDescription:
    "Ordner auf Ihrem Computer, die Module lesen, ändern und mit Git verwalten dürfen. Ein Zugriff wird hier oder im Steckbrief des Moduls entzogen.",
  foldersReadFailed: "Die Ordner konnten nicht gelesen werden",
  foldersLoading: "Ordner werden geladen…",
  foldersEmpty: "Keinem Modul ist ein Ordner des Computers freigegeben.",
  folderDescription: (path: string, module: string, byAgent: boolean, date: string) =>
    `${path} · Modul ${module} · freigegeben${byAgent ? " durch den Agenten" : ""} am ${date}`,
  revokeFolder: (label: string) => `Zugriff auf ${label} entziehen`,
  revokeFolderTitle: (label: string) => `Zugriff auf „${label}“ entziehen?`,
  revokeFolderMessage: (module: string, path: string) =>
    `${module} kann ${path} nicht mehr lesen oder ändern. Die Dateien bleiben auf Ihrem Computer.`,
  noSpaceTitle: "Kein Arbeitsbereich geöffnet",
  noSpaceDescription: "Zugriffe gehören zu einem Arbeitsbereich: Öffnen Sie einen über den Startbildschirm von Alfred.",
};

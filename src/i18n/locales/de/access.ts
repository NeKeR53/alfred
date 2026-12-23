import type { access as reference } from "../fr/access";

/** Libellés de la rubrique `access` en allemand. Mêmes clés et arguments que `../fr/access.ts`. */
export const access: typeof reference = {
  list: "Worauf jedes Modul zugreifen kann",
  none: "Kein Modul greift auf Ihre Ordner oder Konten zu.",
  readsAndWrites: "liest und schreibt",
  removed: (module: string, what: string) => `${module} greift nicht mehr auf „${what}“ zu`,
  notRestored: "Der Zugriff wurde nicht wiederhergestellt",
  notRevoked: "Der Zugriff wurde nicht entzogen",
  grantsTitle: "Erteilte Zugriffe",
  grantsReadFailed: "Die erteilten Zugriffe konnten nicht gelesen werden",
  grantsLoading: "Zugriffe werden geladen…",
  foldersTitle: "Ordner des Computers",
  foldersReadFailed: "Die Ordner konnten nicht gelesen werden",
  noSpaceTitle: "Kein Arbeitsbereich geöffnet",
  noSpaceDescription: "Zugriffe gehören zu einem Arbeitsbereich: Öffnen Sie einen über den Startbildschirm von Alfred.",
};

import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useShell } from "../../shell/store";
import { openActivity } from "../activity/open";
import { openModules } from "../modules/page/open";

/**
 * Anciennes rubriques des Réglages, devenues la page Activité : un lien qui y menait ouvre Activité, sur le Suivi ou
 * sur l’Historique.
 */
const MOVED_TO_ACTIVITY: Record<string, "track" | "history"> = {
  automations: "track",
  scripts: "track",
  states: "track",
  journal: "history",
};

/** Ouvre les Réglages sur une rubrique. */
export function openSettings(tab: string) {
  const moved = MOVED_TO_ACTIVITY[tab];
  if (moved) return openActivity({ tab: moved });
  const shell = useShell.getState();
  shell.setView({ kind: "settings" });
  shell.setActiveTab(SETTINGS_SECTION, tab);
}

/** Ouvre la page d’un module dans les Réglages (groupe « Modules ») : tous ses réglages au même endroit. */
export function openModuleSettings(module: string) {
  openSettings(`module:${module}`);
}

/** Ouvre les marketplaces branchés (sources de modules et de skills) : onglet Marketplaces de la page Plugins. */
export function openMarketplaces() {
  openModules({ tab: "catalog" });
}

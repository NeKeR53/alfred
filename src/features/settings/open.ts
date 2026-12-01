import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useShell } from "../../shell/store";
import { openModules } from "../modules/page/open";

/** Ouvre les Réglages sur une rubrique. */
export function openSettings(tab: string) {
  const shell = useShell.getState();
  shell.setView({ kind: "settings" });
  shell.setActiveTab(SETTINGS_SECTION, tab);
}

/** Ouvre la fiche d’un module, dans la page Modules (onglet Installés). */
export function openModuleSettings(module: string) {
  openModules({ module });
}

/** Ouvre le catalogue des modules à importer et les marketplaces branchés : onglet Catalogue de la page Modules. */
export function openMarketplaces() {
  openModules({ tab: "catalog" });
}

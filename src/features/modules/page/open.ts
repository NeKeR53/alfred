import { create } from "zustand";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";

export type ModulesTab = "installed" | "catalog" | "skills" | "accounts";

/** Nom de la page qui réunit marketplaces, modules, skills et comptes : à changer ici seulement. */
export const PLUGINS_LABEL = "Plugins";

interface ModulesPageState {
  tab: ModulesTab;
  /** Élément choisi dans chaque onglet : sa fiche s’affiche dans le panneau de détail. */
  installed: string | null;
  catalog: string | null;
  /** `space:<nom>` ou `local:<dossier>`. */
  skills: string | null;
  accounts: string | null;
}

/** État de la page Plugins (anciennement Modules) : onglet ouvert et élément choisi dans chaque onglet. */
export const useModulesPage = create<ModulesPageState>(() => ({
  tab: "installed",
  installed: null,
  catalog: null,
  skills: null,
  accounts: null,
}));

/**
 * Ouvre la page Plugins, sur un onglet ; `module` ouvre la fiche d’un module installé, `entry` celle d’un module du
 * catalogue (`marketplace/module`), d’un skill (`space:<nom>`) ou d’un compte.
 */
export function openModules(options: { tab?: ModulesTab; module?: string; entry?: string } = {}) {
  const tab = options.tab ?? (options.module ? "installed" : useModulesPage.getState().tab);
  useModulesPage.setState((state) => ({
    tab,
    installed: options.module ?? state.installed,
    ...(options.entry && tab !== "installed" ? { [tab]: options.entry } : {}),
  }));
  const shell = useShell.getState();
  // Depuis les Réglages, on y reste : la même liste est dans leur groupe Plugins (rubrique `plugins:<onglet>`).
  if (shell.view.kind === "settings") {
    shell.setActiveTab(SETTINGS_SECTION, `plugins:${tab}`);
    return;
  }
  shell.setView({ kind: "modules" });
}

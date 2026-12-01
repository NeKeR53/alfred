import { create } from "zustand";
import { useShell } from "../../../shell/store";

export type ModulesTab = "installed" | "catalog" | "accounts";

interface ModulesPageState {
  tab: ModulesTab;
  /** Élément choisi dans chaque onglet : sa fiche s’affiche dans le panneau de détail. */
  installed: string | null;
  catalog: string | null;
  accounts: string | null;
}

/** État de la page Modules : onglet ouvert et élément choisi dans chaque onglet. */
export const useModulesPage = create<ModulesPageState>(() => ({
  tab: "installed",
  installed: null,
  catalog: null,
  accounts: null,
}));

/**
 * Ouvre la page Modules, sur un onglet ; `module` ouvre la fiche d’un module installé, `entry` celle d’un module du
 * catalogue (`marketplace/module`) ou d’un compte.
 */
export function openModules(options: { tab?: ModulesTab; module?: string; entry?: string } = {}) {
  const tab = options.tab ?? (options.module ? "installed" : useModulesPage.getState().tab);
  useModulesPage.setState((state) => ({
    tab,
    installed: options.module ?? state.installed,
    ...(options.entry && tab !== "installed" ? { [tab]: options.entry } : {}),
  }));
  const shell = useShell.getState();
  // Ouverte depuis les Réglages : ils se ferment, la page passe devant.
  if (shell.view.kind === "settings") shell.closeSettings();
  shell.setView({ kind: "modules" });
}

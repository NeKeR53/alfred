import { create } from "zustand";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";
import { useModules } from "../store";

/**
 * Onglets de la page Plugins (le créateur) : ses modules, les modules installés d’un marketplace, les marketplaces,
 * les dépendances (APM et skills). `accounts` ne reste que pour la rubrique des Réglages.
 */
export type ModulesTab = "mine" | "installed" | "catalog" | "skills" | "accounts";

/** Nom de la page qui réunit modules, marketplaces et dépendances : à changer ici seulement. */
export const PLUGINS_LABEL = "Plugins";

interface ModulesPageState {
  tab: ModulesTab;
  /** Module dont la page de création est ouverte, au centre, à la place de la liste. */
  opened: string | null;
  catalog: string | null;
  /** `space:<nom>` ou `local:<dossier>`. */
  skills: string | null;
  accounts: string | null;
}

/** État de la page Plugins : onglet ouvert, module ouvert, élément choisi dans les onglets à fiche. */
export const useModulesPage = create<ModulesPageState>(() => ({
  tab: "mine",
  opened: null,
  catalog: null,
  skills: null,
  accounts: null,
}));

/** L’onglet d’un module : « Installés » s’il vient d’un marketplace, sinon « Mes modules ». */
export function tabOfModule(module: string): ModulesTab {
  const found = useModules.getState().overview?.find((candidate) => candidate.module === module);
  return found?.origin.kind === "marketplace" ? "installed" : "mine";
}

/**
 * Ouvre la page Plugins, sur un onglet ; `module` ouvre la page de création d’un module, `entry` la fiche d’un
 * marketplace, d’un skill (`space:<nom>`) ou d’un compte. Un module s’ouvre toujours sur la page Plugins, même depuis
 * les Réglages : sa création n’y a pas sa place.
 */
export function openModules(options: { tab?: ModulesTab; module?: string; entry?: string } = {}) {
  const tab = options.tab ?? (options.module ? tabOfModule(options.module) : useModulesPage.getState().tab);
  useModulesPage.setState((state) => ({
    tab,
    opened: options.module ?? (options.tab ? null : state.opened),
    ...(options.entry && tab !== "mine" && tab !== "installed" ? { [tab]: options.entry } : {}),
  }));
  const shell = useShell.getState();
  // Depuis les Réglages, une liste y reste : la même est dans leur groupe Plugins (rubrique `plugins:<onglet>`).
  if (shell.view.kind === "settings" && !options.module) {
    shell.setActiveTab(SETTINGS_SECTION, `plugins:${tab === "mine" ? "installed" : tab}`);
    return;
  }
  shell.setView({ kind: "modules" });
}

/** Ferme la page de création : la liste de l’onglet revient telle quelle. */
export function closeModule() {
  useModulesPage.setState({ opened: null });
}

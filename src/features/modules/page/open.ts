import { create } from "zustand";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";
import { useModules } from "../store";

/**
 * Onglets de la page Création (le créateur) : le tableau de bord des modules faits ici, les modules installés d’un
 * marketplace, les skills, les comptes et clés, les marketplaces.
 */
export type ModulesTab = "dashboard" | "installed" | "catalog" | "skills" | "accounts";

interface ModulesPageState {
  tab: ModulesTab;
  /** Module dont la page de création est ouverte, au centre, à la place de la liste. */
  opened: string | null;
  catalog: string | null;
  /** `space:<nom>` ou `local:<dossier>`. */
  skills: string | null;
  accounts: string | null;
}

/** État de la page Création : onglet ouvert, module ouvert, élément choisi dans les onglets à fiche. */
export const useModulesPage = create<ModulesPageState>(() => ({
  tab: "dashboard",
  opened: null,
  catalog: null,
  skills: null,
  accounts: null,
}));

/** L’onglet d’un module : « Installés » s’il vient d’un marketplace, sinon le tableau de bord. */
export function tabOfModule(module: string): ModulesTab {
  const found = useModules.getState().overview?.find((candidate) => candidate.module === module);
  return found?.origin.kind === "marketplace" ? "installed" : "dashboard";
}

/**
 * Ouvre la page Création, sur un onglet ; `module` ouvre la page de création d’un module, `entry` la fiche d’un
 * marketplace, d’un skill (`space:<nom>`) ou d’un compte. Un module s’ouvre toujours sur la page Création, même depuis
 * les Réglages : sa création n’y a pas sa place.
 */
export function openModules(options: { tab?: ModulesTab; module?: string; entry?: string } = {}) {
  const tab = options.tab ?? (options.module ? tabOfModule(options.module) : useModulesPage.getState().tab);
  useModulesPage.setState((state) => ({
    tab,
    opened: options.module ?? (options.tab ? null : state.opened),
    ...(options.entry && tab !== "installed" && tab !== "dashboard" ? { [tab]: options.entry } : {}),
  }));
  const shell = useShell.getState();
  // Les Réglages ont les Skills, les Marketplaces et la page d’usage de chaque module ; le reste est la création, sur la
  // page Création, que seul le profil créateur a. Pour l’utilisateur, un module s’ouvre sur sa page des Réglages.
  const creator = shell.profile === "creator";
  if ((tab === "catalog" || tab === "skills") && (shell.view.kind === "settings" || !creator)) {
    if (shell.view.kind !== "settings") shell.setView({ kind: "settings" });
    shell.setActiveTab(SETTINGS_SECTION, `plugins:${tab}`);
    return;
  }
  if (!creator) {
    if (options.module) {
      if (shell.view.kind !== "settings") shell.setView({ kind: "settings" });
      shell.setActiveTab(SETTINGS_SECTION, `module:${options.module}`);
    }
    return;
  }
  shell.setView({ kind: "modules" });
}

/** Ferme la page de création : la liste de l’onglet revient telle quelle. */
export function closeModule() {
  useModulesPage.setState({ opened: null });
}

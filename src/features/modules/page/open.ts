import type { ReactNode } from "react";
import { create } from "zustand";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { isCreator, useShell } from "../../../shell/store";
import { useModules } from "../store";

/**
 * Création = ce que le créateur crée ; Réglages = comment on utilise Alfred. La page Création n’a que le tableau de
 * bord de ses modules (`dashboard`). Les modules installés et proposés, les marketplaces, les skills, les comptes et
 * clés sont des rubriques de Réglages > Extensions (`plugins:<onglet>`), pour tous les profils.
 */
export type ModulesTab = "dashboard" | "modules" | "catalog" | "skills" | "accounts";

interface ModulesPageState {
  /** `dashboard` sur la page Création ; sinon la rubrique d’Extensions ouverte. */
  tab: ModulesTab;
  /** Module fait ici, ouvert sur la page Création. */
  opened: string | null;
  /** Module proposé par un marketplace, ouvert dans sa fenêtre (clé du catalogue). */
  offer: string | null;
  catalog: string | null;
  /** `space:<nom>` ou `local:<dossier>`. */
  skills: string | null;
  accounts: string | null;
}

/** État de la page Création et des rubriques d’Extensions : rubrique ouverte, élément ouvert dans chacune. */
export const useModulesPage = create<ModulesPageState>(() => ({
  tab: "dashboard",
  opened: null,
  offer: null,
  catalog: null,
  skills: null,
  accounts: null,
}));

// Changer de rubrique ferme les fenêtres des autres : en revenant, aucune ne se rouvre toute seule. Le module ouvert
// sur la page Création reste : une visite des Réglages ne le ferme pas.
useModulesPage.subscribe((state, previous) => {
  if (state.tab === previous.tab) return;
  const kept = (tab: ModulesTab) => state.tab === tab;
  const stale =
    (!kept("modules") && state.offer !== null) ||
    (!kept("catalog") && state.catalog !== null) ||
    (!kept("skills") && state.skills !== null) ||
    (!kept("accounts") && state.accounts !== null);
  if (!stale) return;
  useModulesPage.setState({
    ...(kept("modules") ? {} : { offer: null }),
    ...(kept("catalog") ? {} : { catalog: null }),
    ...(kept("skills") ? {} : { skills: null }),
    ...(kept("accounts") ? {} : { accounts: null }),
  });
});

/**
 * Fiche publiée par la page Création, pour le panneau de détail de la coquille, et ouverture du panneau. Fermer le
 * panneau garde le choix.
 */
export const useModulesDetail = create<{ detail: ReactNode; open: boolean }>(() => ({ detail: null, open: false }));

/**
 * Un module fait ici (pas venu d’un marketplace) : sa création est sur la page Création. Un module encore inconnu de la
 * fiche des modules vient d’être créé (skill, agent) : il est fait ici.
 */
function isOwnModule(module: string): boolean {
  const found = useModules.getState().overview?.find((candidate) => candidate.module === module);
  return found?.origin?.kind !== "marketplace";
}

/**
 * Ouvre l’endroit d’un élément. Une rubrique d’Extensions (`modules`, `catalog`, `skills`, `accounts`) s’ouvre dans
 * les Réglages ; `entry` y ouvre un marketplace, un skill (`space:<nom>`) ou un compte. Un module fait ici s’ouvre sur la
 * page Création (profil créateur) ; un module installé, sur sa page des Réglages.
 */
export function openModules(options: { tab?: ModulesTab; module?: string; entry?: string } = {}) {
  const shell = useShell.getState();
  const toSettings = (tab: string) => {
    if (shell.view.kind !== "settings") shell.setView({ kind: "settings" });
    shell.setActiveTab(SETTINGS_SECTION, tab);
  };
  const tab = options.tab;
  if (tab && tab !== "dashboard") {
    useModulesPage.setState({ tab, ...(options.entry && tab !== "modules" ? { [tab]: options.entry } : {}) });
    toSettings(`plugins:${tab}`);
    return;
  }
  const module = options.module;
  const creator = isCreator(shell);
  if (module && !(creator && (tab === "dashboard" || isOwnModule(module)))) {
    toSettings(`module:${module}`);
    return;
  }
  if (!creator) return;
  useModulesPage.setState((state) => ({ tab: "dashboard", opened: module ?? (tab ? null : state.opened) }));
  shell.setView({ kind: "modules" });
  if (module) useModulesDetail.setState({ open: true });
}

/** Ouvre la page d’un module dans les Réglages, là où se règlent ses comptes : c’est son usage, pas sa création. */
export function openModuleSettings(module: string) {
  const shell = useShell.getState();
  if (shell.view.kind !== "settings") shell.setView({ kind: "settings" });
  shell.setActiveTab(SETTINGS_SECTION, `module:${module}`);
}

/** Oublie le module ouvert et le module proposé ouvert : leur fenêtre se ferme. */
export function closeModule() {
  useModulesPage.setState({ opened: null, offer: null });
}

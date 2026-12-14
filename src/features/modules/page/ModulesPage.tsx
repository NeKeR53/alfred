/**
 * Page Création, l’atelier du créateur : cinq onglets fixes dans la barre du haut (Tableau de bord des modules faits
 * ici, Installés, Skills, Comptes et clés, Marketplaces), le contenu de l’onglet au centre. Un module s’ouvre au
 * centre, sur sa page de création (`ModuleCreationPage`), sans panneau de détail ; un marketplace ou un skill garde sa
 * fiche dans le panneau de détail (recette « Liste et fiche »).
 */
import { lazy, type ReactNode } from "react";
import type { TabItem } from "socle-ui";
import { create } from "zustand";
import { useT } from "../../../i18n";
import { useShell } from "../../../shell/store";
import { openModulesHook } from "../store";
import { type ModulesTab, openModules, useModulesPage } from "./open";

// Une notification (partage en échec) ouvre la fiche du module.
openModulesHook.current = (module) => openModules({ module });

const TABS: ModulesTab[] = ["dashboard", "installed", "skills", "accounts", "catalog"];

/**
 * Contenu de la page Modules : chargé à la première visite, monté seulement affiché, et seul l’onglet ouvert se
 * calcule. Il publie sa fiche ici, pour le panneau de détail de la coquille.
 */
export const ModulesView = lazy(() => import("./ModulesView"));
export const useModulesDetail = create<{ detail: ReactNode; open: boolean }>(() => ({ detail: null, open: false }));

/**
 * La fiche publiée par l’onglet, lue ici seulement : quand elle change, seul ce composant se redessine. La coquille ne
 * lit que sa présence ; sinon chaque fiche publiée redessinerait la coquille, donc la vue qui l’a publiée, qui en
 * publierait une nouvelle : une boucle sans fin dès que la fiche n’est pas mémoïsée (React Compiler absent).
 */
function ModulesDetail() {
  return useModulesDetail((state) => state.detail);
}

/** Élément choisi de l’onglet, pour les onglets à fiche (marketplaces, dépendances, comptes). */
const chosenOf = (state: ReturnType<typeof useModulesPage.getState>) =>
  state.tab === "installed" || state.tab === "dashboard" ? null : state[state.tab];

// Un élément choisi (clic, flèches, notification) ouvre sa fiche ; fermer le panneau garde le choix.
useModulesPage.subscribe((state, previous) => {
  const chosen = chosenOf(state);
  if (chosen && (chosen !== chosenOf(previous) || state.tab !== previous.tab))
    useModulesDetail.setState({ open: true });
});

export interface ModulesFrame {
  views: TabItem[];
  activeView: string;
  onViewChange: (id: string) => void;
  detail: ReactNode;
  isDetailOpen: boolean;
  onDetailOpenChange: (open: boolean) => void;
}

/** Les onglets de la page, sans nombre : la page de création d’un module les reprend dans sa barre. */
export function useModulesViews(): TabItem[] {
  const t = useT();
  const c = t.modules.creator.tabs;
  return [
    { id: "dashboard", label: c.dashboard },
    { id: "installed", label: c.installed },
    // Les skills (et leurs marketplaces APM, avec les dépendances des modules) et les comptes : la création, ici.
    { id: "skills", label: c.dependencies },
    { id: "accounts", label: t.modules.tabs.accounts },
    { id: "catalog", label: c.marketplaces },
  ];
}

/** Les morceaux de la page Modules pour la coquille : onglets et panneau de détail (le contenu est `ModulesView`). */
export function useModulesFrame(): ModulesFrame {
  const views = useModulesViews();
  const tab = useModulesPage((state) => state.tab);
  // Hors de la page, la fiche ne compte pas : la vue qui la retire en partant ne redessine pas la coquille.
  const shown = useShell((state) => state.view.kind === "modules");
  const hasDetail = useModulesDetail((state) => shown && Boolean(state.detail));
  const open = useModulesDetail((state) => shown && state.open);
  return {
    views,
    activeView: tab,
    onViewChange: (id) => {
      if (TABS.includes(id as ModulesTab)) useModulesPage.setState({ tab: id as ModulesTab, opened: null });
    },
    detail: hasDetail ? <ModulesDetail /> : null,
    isDetailOpen: open,
    onDetailOpenChange: (next) => useModulesDetail.setState({ open: next }),
  };
}

/**
 * Page Création, l’atelier du créateur : ce qu’il crée, rien d’autre. Le tableau de bord de ses modules, sans onglet
 * puisqu’il est seul. Les modules installés, les marketplaces, les skills et les comptes servent à utiliser Alfred :
 * ils sont dans Réglages > Extensions (`open.ts`).
 */
import { lazy, type ReactNode } from "react";
import type { TabItem } from "socle-ui";
import { openModules, useModulesDetail, useModulesPage } from "../../../shell/openModules";
import { useShell } from "../../../shell/store";
import { openModulesHook } from "../../moduleStore/api";

export { useModulesDetail };

// Une notification (partage en échec) ouvre la fiche du module.
openModulesHook.current = (module) => openModules({ module });

/**
 * Contenu de la page Modules : chargé à la première visite, monté seulement affiché, et seul l’onglet ouvert se
 * calcule. Il publie sa fiche ici, pour le panneau de détail de la coquille.
 */
export const ModulesView = lazy(() => import("./ModulesView"));

/**
 * La fiche publiée par l’onglet, lue ici seulement : quand elle change, seul ce composant se redessine. La coquille ne
 * lit que sa présence ; sinon chaque fiche publiée redessinerait la coquille, donc la vue qui l’a publiée, qui en
 * publierait une nouvelle : une boucle sans fin dès que la fiche n’est pas mémoïsée (React Compiler absent).
 */
function ModulesDetail() {
  return useModulesDetail((state) => state.detail);
}

// Un module choisi (clic, flèches, notification) ouvre sa fiche ; fermer le panneau garde le choix.
useModulesPage.subscribe((state, previous) => {
  if (state.opened && state.opened !== previous.opened) useModulesDetail.setState({ open: true });
});

export interface ModulesFrame {
  views: TabItem[] | undefined;
  activeView: string;
  onViewChange: (id: string) => void;
  detail: ReactNode;
  isDetailOpen: boolean;
  onDetailOpenChange: (open: boolean) => void;
}

/** Les onglets de la page : aucun, le tableau de bord est seul (pas même une barre d’onglets vide). */
function useModulesViews(): TabItem[] | undefined {
  return undefined;
}

/** Les morceaux de la page Modules pour la coquille : onglets et panneau de détail (le contenu est `ModulesView`). */
export function useModulesFrame(): ModulesFrame {
  const views = useModulesViews();
  // Hors de la page, la fiche ne compte pas : la vue qui la retire en partant ne redessine pas la coquille.
  const shown = useShell((state) => state.view.kind === "modules");
  const hasDetail = useModulesDetail((state) => shown && Boolean(state.detail));
  const open = useModulesDetail((state) => shown && state.open);
  return {
    views,
    activeView: "dashboard",
    onViewChange: () => undefined,
    detail: hasDetail ? <ModulesDetail /> : null,
    isDetailOpen: open,
    onDetailOpenChange: (next) => useModulesDetail.setState({ open: next }),
  };
}

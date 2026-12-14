/**
 * Page Plugins (nom dans `PLUGINS_LABEL`), entrée fixe du pied de la sidebar (recette « Liste et fiche ») : quatre
 * onglets fixes dans la barre du haut (Marketplaces, Modules, Skills, Comptes et clés), la liste de l’onglet dans le
 * contenu, la fiche de l’élément choisi dans le panneau de détail. « Marketplaces » est l’ancien Catalogue : les
 * modules des marketplaces branchés, et la gestion des marketplaces dans ses actions.
 */
import { lazy, type ReactNode } from "react";
import type { TabItem } from "socle-ui";
import { create } from "zustand";
import { useT } from "../../../i18n";
import { useShell } from "../../../shell/store";
import { useSkills } from "../../skills/store";
import { openModulesHook, useModules } from "../store";
import { type ModulesTab, openModules, useModulesPage } from "./open";

// Une notification (partage en échec) ouvre la fiche du module.
openModulesHook.current = (module) => openModules({ module });

const TABS: ModulesTab[] = ["catalog", "installed", "skills", "accounts"];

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

// Un élément choisi (clic, flèches, notification) ouvre sa fiche ; fermer le panneau garde le choix.
useModulesPage.subscribe((state, previous) => {
  const chosen = state[state.tab];
  if (chosen && (chosen !== previous[previous.tab] || state.tab !== previous.tab))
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

/** Les morceaux de la page Modules pour la coquille : onglets et panneau de détail (le contenu est `ModulesView`). */
export function useModulesFrame(): ModulesFrame {
  const t = useT();
  const tab = useModulesPage((state) => state.tab);
  const count = useModules((state) => state.overview?.length);
  const skills = useSkills((state) => state.list?.space.length);
  // Hors de la page, la fiche ne compte pas : la vue qui la retire en partant ne redessine pas la coquille.
  const shown = useShell((state) => state.view.kind === "modules");
  const hasDetail = useModulesDetail((state) => shown && Boolean(state.detail));
  const open = useModulesDetail((state) => shown && state.open);
  return {
    views: [
      { id: "installed", label: t.modules.tabs.modules(count) },
      { id: "skills", label: t.modules.tabs.skills(skills) },
      { id: "accounts", label: t.modules.tabs.accounts },
      { id: "catalog", label: t.modules.tabs.marketplaces },
    ],
    activeView: tab,
    onViewChange: (id) => {
      if (TABS.includes(id as ModulesTab)) useModulesPage.setState({ tab: id as ModulesTab });
    },
    detail: hasDetail ? <ModulesDetail /> : null,
    isDetailOpen: open,
    onDetailOpenChange: (next) => useModulesDetail.setState({ open: next }),
  };
}

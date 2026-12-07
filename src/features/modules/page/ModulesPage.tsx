/**
 * Page Modules, entrée fixe du pied de la sidebar (recette « Liste et fiche ») : trois onglets fixes dans la barre du
 * haut (Installés, Catalogue, Comptes et clés), la liste de l’onglet dans le contenu, la fiche de l’élément choisi
 * dans le panneau de détail.
 */
import { lazy, type ReactNode } from "react";
import type { TabItem } from "socle-ui";
import { create } from "zustand";
import { openModulesHook, useModules } from "../store";
import { type ModulesTab, openModules, useModulesPage } from "./open";

// Une notification (partage en échec) ouvre la fiche du module.
openModulesHook.current = (module) => openModules({ module });

const TABS: ModulesTab[] = ["installed", "catalog", "accounts"];

/**
 * Contenu de la page Modules : chargé à la première visite, monté seulement affiché, et seul l’onglet ouvert se
 * calcule. Il publie sa fiche ici, pour le panneau de détail de la coquille.
 */
export const ModulesView = lazy(() => import("./ModulesView"));
export const useModulesDetail = create<{ detail: ReactNode; open: boolean }>(() => ({ detail: null, open: false }));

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
  const tab = useModulesPage((state) => state.tab);
  const count = useModules((state) => state.overview?.length);
  const detail = useModulesDetail((state) => state.detail);
  const open = useModulesDetail((state) => state.open);
  return {
    views: [
      { id: "installed", label: count === undefined ? "Installés" : `Installés (${count})` },
      { id: "catalog", label: "Catalogue" },
      { id: "accounts", label: "Comptes et clés" },
    ],
    activeView: tab,
    onViewChange: (id) => {
      if (TABS.includes(id as ModulesTab)) useModulesPage.setState({ tab: id as ModulesTab });
    },
    detail,
    isDetailOpen: open,
    onDetailOpenChange: (next) => useModulesDetail.setState({ open: next }),
  };
}

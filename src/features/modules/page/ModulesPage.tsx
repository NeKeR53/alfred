/**
 * Page Modules, entrée fixe du pied de la sidebar (recette « Liste et fiche ») : trois onglets fixes dans la barre du
 * haut (Installés, Catalogue, Comptes et clés), la liste de l’onglet dans le contenu, la fiche de l’élément choisi
 * dans le panneau de détail.
 */
import type { ReactNode } from "react";
import type { TabItem } from "socle-ui";
import { openModulesHook, useModules } from "../store";
import { useAccountsTab } from "./AccountsTab";
import { useCatalogTab } from "./CatalogTab";
import { useInstalledTab } from "./InstalledTab";
import { type ModulesTab, openModules, useModulesPage } from "./open";

// Une notification (partage en échec) ouvre la fiche du module.
openModulesHook.current = (module) => openModules({ module });

const TABS: ModulesTab[] = ["installed", "catalog", "accounts"];

export interface ModulesFrame {
  views: TabItem[];
  activeView: string;
  onViewChange: (id: string) => void;
  main: ReactNode;
  detail: ReactNode;
}

/** Les morceaux de la page Modules pour la coquille : onglets, contenu, panneau de détail. */
export function useModulesFrame(): ModulesFrame {
  const tab = useModulesPage((state) => state.tab);
  const count = useModules((state) => state.overview?.length);
  const installed = useInstalledTab();
  const catalog = useCatalogTab();
  const accounts = useAccountsTab();
  const shown = tab === "catalog" ? catalog : tab === "accounts" ? accounts : installed;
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
    main: shown.main,
    detail: shown.detail,
  };
}

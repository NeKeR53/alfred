/**
 * Réglages > Extensions : ce qui sert à utiliser Alfred. Modules (installés et proposés), Skills, Comptes et clés, une
 * rubrique pleine chacune (socle-ui, D-644). Marketplaces est une rubrique à sections (`useCatalogSections`). Un élément ouvert s’ouvre dans sa fenêtre ; pas de panneau de
 * droite : il reste fermé et non monté. Seule la rubrique ouverte est montée et calculée.
 */
import { useLayoutEffect } from "react";
import { detailZone } from "../../../shell/DetailZone";
import { useAccountsTab } from "./AccountsTab";
import { useModulesListTab } from "./ModulesTab";
import { type ModulesTab, useModulesPage } from "./open";
import { useSkillsTab } from "./SkillsTab";

function Modules() {
  return useModulesListTab().main;
}

function Skills() {
  return useSkillsTab().main;
}

function Accounts() {
  return useAccountsTab().main;
}

const VIEWS = { modules: Modules, skills: Skills, accounts: Accounts };

export function PluginsRubric({ tab }: { tab: Exclude<ModulesTab, "dashboard" | "catalog"> }) {
  // La rubrique ouverte, avant le premier dessin de la liste : elle ferme les fenêtres des autres.
  useLayoutEffect(() => {
    if (useModulesPage.getState().tab !== tab) useModulesPage.setState({ tab });
  }, [tab]);
  const current = useModulesPage((state) => state.tab);
  if (current !== tab) return null;
  const View = VIEWS[tab];
  return detailZone({
    id: `settings-plugins:${tab}`,
    detail: null,
    isOpen: false,
    onOpenChange: () => undefined,
    children: <View />,
  });
}

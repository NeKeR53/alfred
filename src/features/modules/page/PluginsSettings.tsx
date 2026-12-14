/**
 * Les listes de la page Création dans les Réglages : une rubrique pleine par onglet (socle-ui, D-644), la liste au
 * centre et la fiche de l’élément choisi à droite, comme sur la page. Même état que la page (`useModulesPage`) : un
 * élément choisi ici l’est aussi là-bas.
 */
import { useLayoutEffect } from "react";
import { detailZone } from "../../../shell/DetailZone";
import { useModulesDetail } from "./ModulesPage";
import ModulesView from "./ModulesView";
import { type ModulesTab, useModulesPage } from "./open";

export function PluginsRubric({ tab }: { tab: ModulesTab }) {
  // L’onglet suit la rubrique ouverte, avant le premier dessin de la liste.
  useLayoutEffect(() => {
    if (useModulesPage.getState().tab !== tab) useModulesPage.setState({ tab });
  }, [tab]);
  const current = useModulesPage((state) => state.tab);
  const detail = useModulesDetail((state) => state.detail);
  const open = useModulesDetail((state) => state.open);
  if (current !== tab) return null;
  return detailZone({
    id: `settings-plugins:${tab}`,
    detail,
    isOpen: open,
    onOpenChange: (next) => useModulesDetail.setState({ open: next }),
    children: <ModulesView inSettings />,
  });
}

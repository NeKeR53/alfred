import { type ReactNode, useLayoutEffect } from "react";
import { useAccountsTab } from "./AccountsTab";
import { useCatalogTab } from "./CatalogTab";
import { useInstalledTab } from "./InstalledTab";
import { useModulesDetail } from "./ModulesPage";
import { useModulesPage } from "./open";
import { useSkillsTab } from "./SkillsTab";

/** Donne la fiche de l’onglet au panneau de détail de la coquille ; la retire quand l’onglet part. */
function useDetail(detail: ReactNode) {
  useLayoutEffect(() => {
    useModulesDetail.setState({ detail });
  }, [detail]);
  useLayoutEffect(() => () => useModulesDetail.setState({ detail: null }), []);
}

function Installed() {
  const { main, detail } = useInstalledTab();
  useDetail(detail);
  return main;
}

function Catalog() {
  const { main, detail } = useCatalogTab();
  useDetail(detail);
  return main;
}

function Skills() {
  const { main, detail } = useSkillsTab();
  useDetail(detail);
  return main;
}

function Accounts() {
  const { main, detail } = useAccountsTab();
  useDetail(detail);
  return main;
}

/** Contenu de la page Plugins : seul l’onglet ouvert est monté et calculé. */
export default function ModulesView() {
  const tab = useModulesPage((state) => state.tab);
  if (tab === "catalog") return <Catalog />;
  if (tab === "skills") return <Skills />;
  if (tab === "accounts") return <Accounts />;
  return <Installed />;
}

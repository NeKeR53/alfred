import { lazy, type ReactNode, Suspense, useLayoutEffect } from "react";
import { useAccountsTab } from "./AccountsTab";
import { useCatalogTab } from "./CatalogTab";
import { type ModulesList, useModulesTab } from "./InstalledTab";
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

const ModuleCreationPage = lazy(() => import("./ModuleCreationPage"));
const DashboardTab = lazy(() => import("./DashboardTab"));

/** Mes modules, Installés : leurs fenêtres seules vont au panneau, sans fiche. */
function Modules({ which }: { which: ModulesList }) {
  const { main, detail } = useModulesTab(which);
  return (
    <>
      {main}
      {detail}
    </>
  );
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

/**
 * Contenu de la page Création : seul l’onglet ouvert est monté et calculé ; un module ouvert prend la place de la
 * liste. Dans les Réglages (`inSettings`), la rubrique Modules liste tous les modules, et un module s’ouvre sur la
 * page Création.
 */
export default function ModulesView({ inSettings = false }: { inSettings?: boolean }) {
  const tab = useModulesPage((state) => state.tab);
  const opened = useModulesPage((state) => state.opened);
  if (opened && !inSettings)
    return (
      <Suspense fallback={null}>
        <ModuleCreationPage key={opened} moduleId={opened} />
      </Suspense>
    );
  if (tab === "dashboard" && !inSettings)
    return (
      <Suspense fallback={null}>
        <DashboardTab />
      </Suspense>
    );
  if (tab === "catalog") return <Catalog />;
  if (tab === "skills") return <Skills />;
  if (tab === "accounts") return <Accounts />;
  return <Modules which={inSettings ? "all" : "installed"} />;
}

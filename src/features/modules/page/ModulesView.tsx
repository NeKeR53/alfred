import { lazy, type ReactNode, Suspense, useEffect, useLayoutEffect } from "react";
import { useShell } from "../../../shell/store";
import { useAccountsTab } from "./AccountsTab";
import { useCatalogTab } from "./CatalogTab";
import { readCreatorStatus } from "./creatorStatus";
import { type ModulesList, useModulesTab } from "./InstalledTab";
import { useModulesDetail, useModulesPage } from "./open";
import { useSkillsTab } from "./SkillsTab";

/** Donne la fiche de l’onglet au panneau de détail de la coquille ; la retire quand l’onglet part. */
function useDetail(detail: ReactNode) {
  useLayoutEffect(() => {
    useModulesDetail.setState({ detail });
  }, [detail]);
  useLayoutEffect(() => () => useModulesDetail.setState({ detail: null }), []);
}

const ModuleDetail = lazy(() => import("./ModuleDetail"));
const DashboardTab = lazy(() => import("./DashboardTab"));

/**
 * Fiche du module choisi, au panneau de détail : la page Création seule l’a ; dans les Réglages, un module s’ouvre sur
 * la page Création.
 */
function ModuleFiche({ inSettings }: { inSettings: boolean }) {
  const opened = useModulesPage((state) => state.opened);
  // Un module retiré de l’espace quitte le choix : son panneau se ferme.
  const gone = useShell(
    (state) =>
      opened !== null &&
      state.snapshot !== null &&
      state.snapshot !== undefined &&
      !state.snapshot.modules.some((module) => module.id === opened),
  );
  useEffect(() => {
    if (gone) useModulesPage.setState({ opened: null });
  }, [gone]);
  useDetail(
    opened && !inSettings ? (
      <Suspense fallback={null}>
        <ModuleDetail key={opened} moduleId={opened} />
      </Suspense>
    ) : null,
  );
  return null;
}

/** Mes modules, Installés : la liste au centre, ses fenêtres à côté, la fiche du module choisi au panneau. */
function Modules({ which, inSettings }: { which: ModulesList; inSettings: boolean }) {
  const { main, detail } = useModulesTab(which);
  return (
    <>
      {main}
      {detail}
      <ModuleFiche inSettings={inSettings} />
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
 * Contenu de la page Création : seul l’onglet ouvert est monté et calculé ; un module choisi ouvre sa fiche dans le
 * panneau de détail, la liste reste au centre. Dans les Réglages (`inSettings`), la rubrique Modules liste tous les
 * modules, et un module s’ouvre sur la page Création.
 */
export default function ModulesView({ inSettings = false }: { inSettings?: boolean }) {
  const tab = useModulesPage((state) => state.tab);
  const dashboard = tab === "dashboard" && !inSettings;
  // L’état git et les tests se lisent dès l’ouverture, pendant que le tableau de bord se charge : il s’affiche avec.
  useEffect(() => {
    if (dashboard) void readCreatorStatus();
  }, [dashboard]);
  if (dashboard)
    return (
      <>
        <Suspense fallback={null}>
          <DashboardTab />
        </Suspense>
        <ModuleFiche inSettings={false} />
      </>
    );
  if (tab === "catalog") return <Catalog />;
  if (tab === "skills") return <Skills />;
  if (tab === "accounts") return <Accounts />;
  return <Modules which={inSettings ? "all" : "installed"} inSettings={inSettings} />;
}

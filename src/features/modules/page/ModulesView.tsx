import { lazy, type ReactNode, Suspense, useEffect, useLayoutEffect } from "react";
import { useShell } from "../../../shell/store";
import { readCreatorStatus } from "./creatorStatus";
import { useModulesDetail, useModulesPage } from "./open";

/** Donne la fiche au panneau de détail de la coquille ; la retire quand la vue part. */
function useDetail(detail: ReactNode) {
  useLayoutEffect(() => {
    useModulesDetail.setState({ detail });
  }, [detail]);
  useLayoutEffect(() => () => useModulesDetail.setState({ detail: null }), []);
}

const ModuleDetail = lazy(() => import("./ModuleDetail"));
const DashboardTab = lazy(() => import("./DashboardTab"));

/** Fiche du module choisi, au panneau de détail de la page Création. */
function ModuleFiche() {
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
    opened ? (
      <Suspense fallback={null}>
        <ModuleDetail key={opened} moduleId={opened} />
      </Suspense>
    ) : null,
  );
  return null;
}

/**
 * Contenu de la page Création : le tableau de bord des modules faits ici. Les rubriques d’usage (modules installés,
 * marketplaces, skills, comptes) sont dans Réglages > Extensions (`PluginsSettings`).
 */
export default function ModulesView() {
  // L’état git et les tests se lisent dès l’ouverture, pendant que le tableau de bord se charge : il s’affiche avec.
  useEffect(() => {
    void readCreatorStatus();
  }, []);
  return (
    <>
      <Suspense fallback={null}>
        <DashboardTab />
      </Suspense>
      <ModuleFiche />
    </>
  );
}

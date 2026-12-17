import { lazy, Suspense, useEffect } from "react";
import { useShell } from "../../../shell/store";
import { useModulesPage } from "./open";

const DashboardTab = lazy(() => import("./DashboardTab"));
const ModulePage = lazy(() => import("./creation/ModulePage"));

/**
 * Contenu de la page Création : le tableau des modules faits ici, ou la page de création du module ouvert, à sa place
 * (retour « Modules »). Rien ne va au panneau de détail. Les rubriques d’usage (modules installés, marketplaces,
 * skills, comptes) sont dans Réglages > Extensions (`PluginsSettings`).
 */
export default function ModulesView() {
  const opened = useModulesPage((state) => state.opened);
  // Un module retiré de l’espace ferme sa page : le tableau revient.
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
  return (
    <Suspense fallback={null}>{opened ? <ModulePage key={opened} moduleId={opened} /> : <DashboardTab />}</Suspense>
  );
}

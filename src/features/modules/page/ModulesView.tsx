import { lazy, Suspense, useEffect } from "react";
import { TopBarActionsProvider } from "socle-ui";
import { setBuiltInTopBar } from "../../../shell/builtInTopBar";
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
  // La page partie, ses actions quittent la barre du haut.
  useEffect(() => () => setBuiltInTopBar(null, {}), []);
  // Sous la barre du haut d’AppShell : pas de titre répété, Actualiser monte dans la barre, recherche et filtres dans
  // le bandeau, tableau accolé au bandeau et aux bords (D-561, D-575, D-608).
  return (
    <TopBarActionsProvider onChange={setBuiltInTopBar}>
      <Suspense fallback={null}>{opened ? <ModulePage key={opened} moduleId={opened} /> : <DashboardTab />}</Suspense>
    </TopBarActionsProvider>
  );
}

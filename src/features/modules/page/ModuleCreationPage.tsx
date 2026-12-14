/**
 * Page de création d’un module, au centre de la page Création, à la place de la liste : un clic sur un module l’ouvre.
 * Le module devient une vue fermable de la barre du haut, après les onglets (D-021) ; ses actions y montent : la
 * principale (publier, mettre à jour), ses réglages d’usage, puis le menu « … ». Le contenu est `SettingsPage` (zone
 * `main`, D-208), sans panneau de détail.
 *
 * Chemin de chargement : la page s’affiche avec ce que la coquille connaît déjà (`snapshot.modules`) ; la fiche des
 * modules (skill, version) et les fichiers se lisent en fond et complètent les rubriques à leur arrivée.
 */
import { Boxes } from "lucide-react";
import { ActionBar, AppShell, Button, EmptyState } from "socle-ui";
import { useT } from "../../../i18n";
import type { ModuleSummary } from "../../../lib/types";
import { useShell } from "../../../shell/store";
import { useModules } from "../store";
import { ModuleCreationContent } from "./ModuleCreation";
import { useModulesViews } from "./ModulesPage";
import { useModuleMenu } from "./moduleMenu";
import { closeModule, type ModulesTab, useModulesPage } from "./open";

const MODULE_VIEW = "module";

export default function ModuleCreationPage({ moduleId }: { moduleId: string }) {
  const t = useT();
  const summary: ModuleSummary | undefined = useShell((state) =>
    state.snapshot?.modules.find((candidate) => candidate.id === moduleId),
  );
  const overview = useModules((state) => state.overview?.find((candidate) => candidate.module === moduleId));
  const menu = useModuleMenu();
  const views = useModulesViews();
  const name = summary?.name ?? overview?.name ?? moduleId;
  const main = overview ? menu.primary(overview) : null;
  const actions = overview ? [...menu.icons(overview), ...menu.menu(overview), ...(main ? [main] : [])] : [];
  return (
    <>
      <AppShell.PageBar
        title={t.shell.creation}
        icon={<Boxes size={16} aria-hidden="true" />}
        hue="violet"
        views={[...views, { id: MODULE_VIEW, label: name, closable: true }]}
        activeView={MODULE_VIEW}
        onViewChange={(id) => {
          if (id === MODULE_VIEW) return;
          useModulesPage.setState({ tab: id as ModulesTab, opened: null });
        }}
        onViewClose={() => closeModule()}
        actions={<ActionBar zone="topbar" actions={actions} />}
      />
      {summary ? (
        <ModuleCreationContent module={summary} />
      ) : (
        <EmptyState
          title={t.modules.creator.notFound}
          action={
            <Button variant="primary" onPress={closeModule}>
              {t.modules.creator.back}
            </Button>
          }
        />
      )}
      {menu.dialogs}
    </>
  );
}

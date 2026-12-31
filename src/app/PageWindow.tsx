import { FileText } from "lucide-react";
import { useEffect } from "react";
import { Alert, EmptyState, Sidebar, AppShell as SocleShell } from "socle-ui";
import { useT } from "../i18n";
import { detailOpen, detailZone } from "../shell/DetailZone";
import { findPage } from "../shell/navigationLayout";
import { cleanView, openView } from "../shell/openViews";
import { pageWindowParams } from "../shell/pageWindowMode";
import { useShell } from "../shell/store";
import type { AgentPageRenderer, AgentPanelRenderer, PageToolsRenderer } from "../shell/types";
import { useSectionFrame } from "./SectionFrame";

export { pageWindowReference } from "../shell/pageWindowMode";

/**
 * Coquille d’une fenêtre de page : la page et son panneau, avec un menu réduit à la page elle-même. Elle suit le
 * même espace que la fenêtre principale, et dit pourquoi elle est vide si la page en a disparu.
 */
export function PageWindow({
  reference,
  renderAgentPanel,
  renderAgentPage,
  renderPageTools,
}: {
  reference: string;
  renderAgentPanel?: AgentPanelRenderer;
  renderAgentPage?: AgentPageRenderer;
  renderPageTools?: PageToolsRenderer;
}) {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const startupError = useShell((state) => state.startupError);
  const found = snapshot ? findPage(snapshot, reference) : undefined;
  // Fenêtre ouverte sur une entrée du menu : la page la lit dans `usePageContext().entry`, comme dans la principale.
  useEffect(() => {
    const entry = pageWindowParams()?.entry as { id?: unknown; label?: unknown; zone?: unknown } | undefined;
    if (!entry || typeof entry.id !== "string") return;
    const label = typeof entry.label === "string" ? entry.label : entry.id;
    const zone = typeof entry.zone === "string" ? entry.zone : reference;
    useShell.setState((state) => ({
      activeEntry: { ...state.activeEntry, [reference]: { id: entry.id as string, label, zone } },
    }));
  }, [reference]);
  // Fenêtre ouverte sur un onglet d’élément : l’onglet s’y rouvre, après la page.
  useEffect(() => {
    const view = pageWindowParams()?.view as { id?: unknown; label?: unknown; params?: unknown } | undefined;
    if (!view || typeof view !== "object") return;
    try {
      openView(`fenêtre:${reference}`, cleanView(view, reference));
    } catch {
      // Des paramètres illisibles : la fenêtre montre la page seule.
    }
  }, [reference]);
  const frame = useSectionFrame({
    // Une panne n’est pas une absence : sans la page, la barre dit « Page », l’encart dit la panne.
    title: found?.page.title ?? (startupError ? t.shell.page.untitled : t.shell.page.notFound),
    sectionId: `fenêtre:${reference}`,
    // Masquée du menu ou non, la page est tout ce que montre sa fenêtre.
    pages: found ? [{ ...found.page, hidden: false }] : [],
    waiting: found?.section?.waiting,
    detachable: false,
    renderAgentPanel,
    renderAgentPage,
    renderPageTools,
  });
  const sidebar = (
    <Sidebar
      selectedId={reference}
      onSelectionChange={() => undefined}
      account={<Sidebar.Account name="Alfred" onSettings={() => useShell.getState().setView({ kind: "settings" })} />}
    >
      <Sidebar.Item id={reference} icon={<FileText size={16} aria-hidden="true" />} label={frame.pageTitle} />
    </Sidebar>
  );
  return (
    <SocleShell
      sidebar={sidebar}
      pageTitle={frame.pageTitle}
      views={found ? frame.views : undefined}
      activeView={found ? frame.activeView : undefined}
      onViewChange={found ? frame.onViewChange : undefined}
      onViewClose={found ? frame.onViewClose : undefined}
      actions={frame.actions}
      history={false}
    >
      {/* Panneau de droite : zone droite d’un Workspace (D-598). */}
      {detailZone({
        id: frame.panelKey ?? reference,
        detail: found ? frame.detail : undefined,
        ...detailOpen(found ? frame : undefined),
        children: found ? (
          frame.main
        ) : startupError ? (
          // L’espace n’a pas pu être lu : la panne se dit, elle ne passe pas pour « aucun espace ouvert ».
          <Alert
            tone="danger"
            title={t.shell.page.spaceNotRead}
            action={{ label: t.shell.page.retry, onPress: () => void useShell.getState().start() }}
          >
            {startupError}
          </Alert>
        ) : (
          <EmptyState
            title={t.shell.page.notFound}
            description={snapshot ? t.shell.page.notInNavigation : t.shell.page.noSpaceOpen}
          />
        ),
      })}
    </SocleShell>
  );
}

/** La page d’une section : ses onglets, sa barre du haut et son panneau de droite. */

import "./register";
import { AppWindow } from "lucide-react";
import { createRef, memo, type ReactNode, useEffect, useState, useSyncExternalStore } from "react";
import {
  type Action,
  ActionBar,
  Alert,
  Button,
  EmptyState,
  ErrorBoundary,
  IconButton,
  NotificationCenter,
  Stack,
  type TabItem,
} from "socle-ui";
import { SetupGate } from "../features/setup/SetupGate";
import { messages, useT } from "../i18n";
import { errorMessage } from "../lib/errors";
import { inTauri } from "../lib/native";
import type { ResolvedPage } from "../lib/types";
import { useAgentPageBars } from "../shell/agentPageBar";
import { badgeText, useBadges } from "../shell/badges";
import { deskCore } from "../shell/core/desk";
import { setExampleMode, useExampleMode } from "../shell/examples";
import { onSelectionChange, selectionOf } from "../shell/frameSelection";
import { NamedIcon } from "../shell/icons";
import { emptyKept, type KeptState, keepPage } from "../shell/keptPages";
import { findPage, isTabHidden } from "../shell/navigationLayout";
import { notify } from "../shell/notifications";
import { openModuleSettings } from "../shell/openSettings";
import { closeView, type OpenedView, useSectionViews, viewKey } from "../shell/openViews";
import { PageFrame } from "../shell/PageFrame";
import { useShell } from "../shell/store";
import { activateTopBarAction, type TopBarActionDescriptor, useTopBarActionStore } from "../shell/topBarActions";
import type { AgentPageRenderer, AgentPanelRenderer, PageToolsRenderer } from "../shell/types";

/**
 * La cloche, un seul élément pour toute l’app : la coquille la repasse à chaque rendu sans la redessiner (budgets de
 * rendu ; elle lit elle-même ses notifications).
 */
export const notificationCenter = <NotificationCenter />;

/**
 * Contenu d’une page de l’espace : son cadre, ou l’état qui explique pourquoi il n’y a encore rien à afficher.
 * `memo` mesuré (budgets de rendu) : une page gardée ne se redessine plus à chaque rendu de la coquille.
 */
const SpacePage = memo(function SpacePage({
  page,
  kind,
  host,
  view,
  shown = true,
  renderAgentPage,
}: {
  page: ResolvedPage;
  kind: "page" | "panel";
  host?: string;
  /** Onglet ouvert sur un élément que montre la page (`usePageContext().view`). */
  view?: (OpenedView & { section: string }) | null;
  /** Faux : page gardée montée, masquée (`keptPages.ts`). */
  shown?: boolean;
  renderAgentPage?: AgentPageRenderer;
}) {
  const t = useT();
  if (page.agent) {
    const [error] = page.errors;
    if (error) return <EmptyState title={t.shell.pageToFix} description={error.message} />;
    // Jamais en panneau : `agent_pages.rs` refuse cette place.
    if (!renderAgentPage || kind === "panel") return <EmptyState title={t.shell.agentPage} size="compact" />;
    return (
      <SetupGate module={page.module} uses={page.uses}>
        {/* Dessinée ici, pas dans un cadre : si elle plante, elle seule est remplacée par l’alerte. */}
        <ErrorBoundary>{renderAgentPage.main(page, shown)}</ErrorBoundary>
      </SetupGate>
    );
  }
  if (page.missing) {
    return (
      <EmptyState
        title={t.shell.pageInProgress}
        description={t.shell.pageNotWritten}
        size={kind === "panel" ? "compact" : "default"}
      />
    );
  }
  // Le panneau n’existe qu’avec un élément choisi dans une page qui marche : il ne montre jamais la configuration d’un
  // compte, qui se fait dans la page.
  if (kind === "panel") return <PageFrame page={page} kind={kind} host={host} view={view} shown={shown} />;
  // Tant qu’un service dont la page a besoin n’est pas prêt, la page d’attente remplace le cadre, qui n’est pas chargé.
  return (
    <SetupGate module={page.module} uses={page.uses}>
      <PageFrame page={page} kind={kind} host={host} view={view} shown={shown} />
    </SetupGate>
  );
});

/** Vrai si le panneau s’affiche sans élément choisi : tout usage autre que le détail. */
export function panelWithoutSelection(panel: Pick<ResolvedPage, "panelRole">): boolean {
  return (panel.panelRole ?? "detail") !== "detail";
}

/** Vrai quand la page a publié un élément choisi (`shell.publish`) : son panneau a de quoi s’afficher. */
function useHasSelection(page: string | undefined): boolean {
  const subscribe = (changed: () => void) => onSelectionChange((published) => published === page && changed());
  return useSyncExternalStore(subscribe, () => (page ? selectionOf(page) != null : false));
}

const windowError = (error: unknown) =>
  notify({
    title: messages().shell.windowNotOpened,
    description: errorMessage(error),
    tone: "error",
  });

/** Icône Lucide nommée en PascalCase par le SDK (`Plus`, `RefreshCw`). */
function LucideIcon({ name }: { name: string }) {
  return <NamedIcon name={name.replace(/([a-z0-9])([A-Z])/g, "$1-$2").toLowerCase()} size={16} />;
}

/**
 * Actions de la page telles que le cadre les décrit, en `Action` de Socle : un clic revient au cadre par
 * l’identifiant de l’action, et c’est lui qui l’exécute (confirmation comprise). Une bascule de vue (`group`) devient
 * une action ordinaire ; la vue affichée est désactivée.
 */
export function frameActions(reference: string, list: readonly TopBarActionDescriptor[] | undefined): Action[] {
  return (list ?? []).map((action) => ({
    id: `frame:${action.id}`,
    label: action.group && action.selected ? messages().shell.viewShown(action.label) : action.label,
    icon: action.icon ? <LucideIcon name={action.icon} /> : undefined,
    primary: action.primary,
    ...(action.kind ? { kind: action.kind } : {}),
    // Une actualisation en cours montre l’attente du socle ; les autres actions en cours sont inactives.
    ...(action.kind === "refresh" && action.running ? { isRefreshing: true } : {}),
    // Le cadre confirme lui-même ses actions destructrices : Socle ne les confirme pas une deuxième fois.
    isDisabled:
      action.disabled || (action.running && action.kind !== "refresh") || (Boolean(action.group) && action.selected),
    onPress: () => activateTopBarAction(reference, action.id),
  }));
}

/**
 * Encart « données d’exemple » en haut d’une page de ce mode : il dit le mode et le quitte (D-253 : un état durable se
 * dit dans le contenu, par un encart local). Hors de ce mode, rien.
 */
export function ExampleNotice({ module }: { module: string }) {
  const t = useT();
  const examples = useExampleMode(module);
  if (!examples || !module) return null;
  return (
    <Alert
      title={t.shell.exampleData}
      action={{
        label: t.shell.leaveExamples,
        onPress: () =>
          void setExampleMode(module, false).catch((error: unknown) =>
            notify({
              title: t.shell.examplesNotLeft,
              description: errorMessage(error),
              tone: "error",
            }),
          ),
      }}
    >
      {t.shell.exampleHint}.
    </Alert>
  );
}

/** Ce que la coquille montre pour une section : la barre du haut, la page, et son panneau de droite. */
export interface SectionFrame {
  pageTitle: string;
  views?: TabItem[];
  activeView?: string;
  onViewChange?: (id: string) => void;
  /** Fermeture d’un onglet ouvert sur un élément (les onglets fixes n’ont pas de croix). */
  onViewClose?: (id: string) => void;
  actions: ReactNode;
  detail?: ReactNode;
  /** Ouverture du panneau demandée par la page (`shell.setPanelVisible`) ou par l’utilisateur ; absent : l’état mémorisé. */
  isDetailOpen?: boolean;
  onDetailOpenChange?: (isOpen: boolean) => void;
  /** La page affichée : la largeur et l’ouverture de son panneau de droite sont mémorisées pour elle seule. */
  panelKey?: string;
  main: ReactNode;
}

/**
 * Corps d’une section : les onglets de ses pages, la page de l’onglet actif et, si elle en déclare un, son panneau
 * de droite ; dans la fenêtre principale comme dans une fenêtre de page.
 */
export function useSectionFrame({
  title,
  sectionId,
  pages,
  waiting: sectionWaiting,
  detachable = true,
  renderAgentPanel,
  renderAgentPage,
  renderPageTools,
  pageActions,
  hidden = false,
}: {
  title: string;
  sectionId: string;
  pages: ResolvedPage[];
  /**
   * Section par instance qui attend encore une instance : ce qu’il faut faire, à la place de ses pages par compte
   * (une page commune de la section, `perInstance` nul, s’affiche).
   */
  waiting?: string | null;
  /** Propose d’ouvrir la page affichée dans sa propre fenêtre (pas dans une fenêtre de page elle-même). */
  detachable?: boolean;
  renderAgentPanel?: AgentPanelRenderer;
  renderAgentPage?: AgentPageRenderer;
  renderPageTools?: PageToolsRenderer;
  /** Actions de la coquille sur la page affichée (renommer, déplacer…), dans le « … » de la barre du haut. */
  pageActions?: (reference: string) => Action[];
  /** Aucune section à l’écran : `main` reste monté, caché, pour les seules pages gardées ; sans elles, il est vide. */
  hidden?: boolean;
}): SectionFrame {
  const t = useT();
  const activeTab = useShell((state) => state.activeTab[sectionId]);
  const activeViewKey = useShell((state) => state.activeView[sectionId]);
  const snapshot = useShell((state) => state.snapshot);
  const counts = useBadges((state) => state.counts);
  const setActiveTab = useShell((state) => state.setActiveTab);
  const visible = pages.filter((page) => !isTabHidden(snapshot, page));
  // Page masquée ouverte autrement que par le menu (Ctrl+K, lien) : un onglet fermable, le temps de la lire.
  const offMenu = pages.find((page) => page.reference === activeTab && !visible.includes(page));
  const fixed: TabItem[] = [
    ...visible.map((page) => ({
      id: page.reference,
      label: counts[page.reference] ? `${page.title} (${badgeText(counts[page.reference])})` : page.title,
    })),
  ];
  // Onglets ouverts sur un élément (`views.open`), après les onglets fixes, fermables (D-021). Un onglet dont la page
  // a quitté l’espace ne s’affiche plus.
  const opened = useSectionViews(sectionId).filter((view) =>
    Boolean(pages.some((page) => page.reference === view.page) || (snapshot && findPage(snapshot, view.page))),
  );
  const views: TabItem[] = [
    ...fixed,
    ...(offMenu ? [{ id: offMenu.reference, label: offMenu.title, closable: fixed.length > 0 }] : []),
    ...opened.map((view) => ({ id: viewKey(view), label: view.label, closable: true })),
  ];
  const openedView = opened.find((view) => viewKey(view) === activeViewKey);
  const fixedId = offMenu || fixed.some((tab) => tab.id === activeTab) ? activeTab : fixed[0]?.id;
  const activeId = openedView ? viewKey(openedView) : fixedId;
  // L’onglet affiché par défaut est retenu : réordonner ou déplacer les onglets ne change pas la page ouverte.
  useEffect(() => {
    if (!openedView && fixedId && fixedId !== activeTab) setActiveTab(sectionId, fixedId);
  }, [openedView, fixedId, activeTab, sectionId, setActiveTab]);
  const page = openedView
    ? (pages.find((candidate) => candidate.reference === openedView.page) ??
      (snapshot ? findPage(snapshot, openedView.page)?.page : undefined))
    : (offMenu ?? visible.find((candidate) => candidate.reference === activeId));
  const frameView = openedView ? { ...openedView, section: sectionId } : null;
  // Un panneau de détail (l’usage par défaut) n’existe que si un élément est choisi (publié par la page) ou ouvert dans
  // un onglet : sinon, ni colonne ni bouton, pas de « Sélectionnez… » dans un panneau vide. Un panneau d’un autre usage
  // (assistant, outils, aperçu, activité) est là dès que la page s’ouvre.
  const selected = useHasSelection(page?.reference);
  const panel =
    page?.panel &&
    !page.panel.hidden &&
    !page.panel.missing &&
    (selected || openedView || panelWithoutSelection(page.panel))
      ? page.panel
      : null;
  // La page attend un compte (le sien, ou à défaut celui de sa section) : ce qu’il faut faire, à sa place.
  const waiting = page?.waiting ?? (sectionWaiting && page?.perInstance !== null ? sectionWaiting : null);
  // Un agent lancé par la page prend la place de son panneau tant que sa conversation est ouverte.
  const agentConversation = useShell((state) => (page ? state.agentPanel[page.reference] : undefined));
  const closeAgentPanel = useShell((state) => state.closeAgentPanel);
  // Ouverture du panneau pilotée (D-398 de Socle) : une page l’ouvre ou le ferme (`shell.setPanelVisible`, agent lancé
  // par la page) ; tant qu’elle n’a rien demandé, l’AppShell garde son état mémorisé.
  const panelHidden = useShell((state) => (page ? state.panelHidden[page.reference] : undefined));
  const setPanelVisible = useShell((state) => state.setPanelVisible);
  const described = useTopBarActionStore((state) => (page ? state.actions[page.reference] : undefined));
  // Page agent de module, ou page dont une conversation prend toute la place : elle donne le nom et les actions de la
  // barre, sans bandeau à elle sous la barre.
  const agentBar = useAgentPageBars((state) => (page ? state.bars[page.reference] : undefined));
  // Zone de la page, remise aux outils de la page (`renderPageTools`) qui ne la lisent qu’après l’affichage. Un objet
  // stable, comme `useRef`, gardé en état : React Compiler refuse qu’une ref passe à une fonction pendant l’affichage.
  const [main] = useState(() => createRef<HTMLDivElement>());
  const live = Boolean(page && !waiting);
  // Les pages visitées restent montées, masquées : y revenir les retrouve telles quelles (`keptPages.ts`).
  // État dérivé : la liste précédente est un état, remplacée pendant l’affichage quand elle change.
  const [keptBefore, setKept] = useState<KeptState>(emptyKept);
  const shownKey = live && page ? (activeId ?? page.reference) : null;
  const kept = keepPage(
    keptBefore,
    live && page && shownKey ? { key: shownKey, page, view: frameView } : null,
    snapshot,
  );
  if (kept !== keptBefore) setKept(kept);

  const actions: Action[] =
    live && page ? [...(agentBar?.actions ?? []), ...frameActions(page.reference, described)] : [];
  // Renommer, déplacer… visent la page de l’onglet fixe, pas un onglet ouvert sur un élément.
  if (live && page && pageActions && !openedView) actions.push(...pageActions(page.reference));

  const body = waiting ? (
    <EmptyState
      title={t.shell.waitingAccount}
      description={waiting}
      action={
        <Button
          variant="primary"
          // Ouvre la page du module dans les Réglages : ses comptes s’y règlent.
          onPress={() => openModuleSettings(sectionId.split("/")[0] ?? "")}
        >
          {t.shell.addAccount}
        </Button>
      }
    />
  ) : page ? null : (
    <EmptyState title={t.shell.emptySection} description={t.shell.emptySectionHint} />
  );

  const detail =
    waiting || !page ? undefined : agentConversation && renderAgentPanel ? (
      renderAgentPanel(agentConversation, () => closeAgentPanel(page.reference))
    ) : page.agent && !page.errors.length && renderAgentPage ? (
      renderAgentPage.detail(page)
    ) : panel ? (
      <SpacePage
        key={`${activeId ?? ""}:${panel.reference}`}
        page={panel}
        kind="panel"
        host={page.reference}
        view={frameView}
      />
    ) : undefined;

  return {
    pageTitle: (live && agentBar?.title) || title,
    ...(page ? { panelKey: page.reference } : {}),
    views: views.length > 1 ? views : undefined,
    activeView: activeId,
    onViewChange: (id) => {
      const view = opened.find((candidate) => viewKey(candidate) === id);
      if (view) useShell.getState().showView(sectionId, id, view.page);
      else setActiveTab(sectionId, id);
    },
    onViewClose: (id) => {
      if (id === offMenu?.reference) {
        if (fixed[0]) setActiveTab(sectionId, fixed[0].id);
        return;
      }
      closeView(sectionId, id, fixed.at(-1)?.id);
    },
    actions: (
      <>
        {actions.length ? <ActionBar actions={actions} zone="topbar" subject={page?.title ?? title} /> : null}
        {detachable && inTauri && live && page ? (
          <IconButton
            icon={<AppWindow size={16} aria-hidden="true" />}
            label={t.shell.openInWindow}
            onPress={() => {
              // Un onglet ouvert sur un élément, ou une entrée de zone ouverte, suit la page dans sa fenêtre.
              const entry = useShell.getState().activeEntry[page.reference];
              void deskCore
                .openPageWindow(
                  page.reference,
                  openedView
                    ? {
                        params: { view: { id: openedView.id, label: openedView.label, params: openedView.params } },
                        key: `view:${openedView.id}`,
                        title: openedView.label,
                      }
                    : entry
                      ? { params: { entry }, key: `entry:${entry.zone}:${entry.id}`, title: entry.label }
                      : {},
                )
                .catch(windowError);
            }}
          />
        ) : null}
        {page && renderPageTools ? renderPageTools(page, main) : null}
        {notificationCenter}
      </>
    ),
    detail,
    isDetailOpen: page && panelHidden !== undefined ? !panelHidden : undefined,
    onDetailOpenChange: page ? (isOpen: boolean) => setPanelVisible(page.reference, isOpen) : undefined,
    main:
      hidden && !kept.pages.length ? null : (
        <Stack rootRef={main} hidden={hidden} fill>
          {live && page ? (
            <Stack padding={{ x: 16, top: 12 }} collapseEmpty>
              <ExampleNotice module={page.module} />
            </Stack>
          ) : null}
          {kept.pages.map((entry) => (
            // L’espace dans la clé : une page de même nom dans un autre espace est un autre cadre.
            <Stack key={`${kept.space}\u0000${entry.key}`} hidden={entry.key !== shownKey} fill>
              <SpacePage
                page={entry.page}
                kind="page"
                view={entry.view}
                shown={entry.key === shownKey}
                renderAgentPage={renderAgentPage}
              />
            </Stack>
          ))}
          {body && !hidden ? <Stack fill>{body}</Stack> : null}
        </Stack>
      ),
  };
}

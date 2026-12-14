/**
 * Coquille d’Alfred sur `AppShell` et `Sidebar` de socle-ui.
 *
 * - Menu de gauche : une entrée par section (icône, compteur, menu « … »), les entrées de zone de ses pages en
 *   sous-pages, puis les conversations de l’agent, chaque délégué sous sa coordinatrice ; en pied, l’entrée Agent,
 *   l’espace de travail ouvert et le compte, qui ouvre les Réglages.
 * - Barre du haut : nom de la section, onglets de ses pages (vues fixes) puis onglets ouverts sur un élément
 *   (`views.open`, fermables, D-021), actions de la page (`ActionBar` zone `topbar`),
 *   outils de la coquille et cloche du centre de notifications. Le mode « données d’exemple » se dit par un encart en
 *   haut de la page (D-253).
 * - Panneau de droite : le panneau déclaré par la page, ou la conversation d’agent qu’elle a lancée.
 */
import { Activity, AppWindow, Bot, Boxes, ListFilter, MoreHorizontal, Plus } from "lucide-react";
import {
  lazy,
  memo,
  type ReactNode,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useSyncExternalStore,
} from "react";
import {
  type Action,
  ActionBar,
  Alert,
  Button,
  DropdownMenu,
  EmptyState,
  IconButton,
  NotificationCenter,
  Sidebar,
  AppShell as SocleShell,
  Stack,
  type TabItem,
} from "socle-ui";
import { type ActivityTab, activityViews, useActivityView } from "../features/activity/open";
import { useActivityAttention } from "../features/activity/useTracked";
import { ModulesView, useModulesFrame } from "../features/modules/page/ModulesPage";
import { openModules } from "../features/modules/page/open";
import { useIsCreator } from "../features/profile/profile";
import { SetupGate } from "../features/setup/SetupGate";
import { spaceList, useSpaceActions } from "../features/space/spaceActions";
import { messages, useT } from "../i18n";
import { inTauri, openPageWindow } from "../lib/native";
import type { CreatedSection, ResolvedPage, ResolvedSection, SectionColor } from "../lib/types";
import { accountName } from "./accountName";
import { useAgentPageBars } from "./agentPageBar";
import { badgeText, sectionCount, startBadges, useBadges } from "./badges";
import { detailOpen, detailZone } from "./DetailZone";
import { setExampleMode, useExampleMode } from "./examples";
import { onSelectionChange, selectionOf } from "./frameBridge";
import { NamedIcon, SectionIcon } from "./icons";
import { emptyKept, type KeptState, keepPage } from "./keptPages";
import type { ZoneRow } from "./MenuZone";
import {
  entryTarget,
  type MenuZone,
  orderedEntries,
  SECTION_ZONE,
  sectionZone,
  startMenuZones,
  useMenuZones,
} from "./menuZones";
import { useNavigationEditor } from "./navigationEditing";
import { findPage, SETTINGS_SECTION } from "./navigationLayout";
import { notify } from "./notifications";
import { closeView, type OpenedView, startOpenViews, useSectionViews, viewKey } from "./openViews";
import { PageFrame } from "./PageFrame";
import { openZoneEntry, runZoneAction } from "./PageZones";
import { sectionHues } from "./sectionHues";
import { useShell, type View } from "./store";
import { activateTopBarAction, type TopBarActionDescriptor, useTopBarActionStore } from "./topBarActions";
import type {
  AgentPageRenderer,
  AgentPanelRenderer,
  AgentSummary,
  AgentZone,
  BuiltInTab,
  ConversationRow,
  PageConversationZones,
  PageToolsRenderer,
} from "./types";

/** Zone dont les lignes sont des conversations : celle d’Alfred, ou les sections des pages. */
type ConversationZone = Pick<AgentZone, "onAction">;

export type {
  AgentPageRenderer,
  AgentPanelRenderer,
  AgentSummary,
  AgentZone,
  BuiltInTab,
  ConversationRow,
  PageToolsRenderer,
} from "./types";

import { useViewTiming } from "./performance/navigationTiming";

// Pages et modale chargées à leur ouverture : le bundle du démarrage ne les porte pas.
const ActivityPage = lazy(() => import("../features/activity/ActivityPage").then((m) => ({ default: m.ActivityPage })));
const SettingsModal = lazy(() => import("./SettingsModal").then((m) => ({ default: m.SettingsModal })));
/**
 * La cloche, un seul élément pour toute l’app : la coquille la repasse à chaque rendu sans la redessiner (budgets de
 * rendu ; elle lit elle-même ses notifications).
 */
const notificationCenter = <NotificationCenter />;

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
        {renderAgentPage.main(page, shown)}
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

/** Vrai quand la page a publié un élément choisi (`shell.publish`) : son panneau a de quoi s’afficher. */
export function useHasSelection(page: string | undefined): boolean {
  const subscribe = useCallback(
    (changed: () => void) => onSelectionChange((published) => published === page && changed()),
    [page],
  );
  return useSyncExternalStore(subscribe, () => (page ? selectionOf(page) != null : false));
}

/** Compteur lu par un lecteur d’écran : « 3 nouveautés ». */
export function countLabel(count: number) {
  return messages().shell.countLabel(count);
}

const windowError = (error: unknown) =>
  notify({
    title: messages().shell.windowNotOpened,
    description: error instanceof Error ? error.message : String(error),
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
              description: error instanceof Error ? error.message : String(error),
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
  builtIn = [],
  waiting: sectionWaiting,
  detachable = true,
  renderAgentPanel,
  renderAgentPage,
  renderPageTools,
  pageActions,
}: {
  title: string;
  sectionId: string;
  pages: ResolvedPage[];
  builtIn?: BuiltInTab[];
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
}): SectionFrame {
  const t = useT();
  const activeTab = useShell((state) => state.activeTab[sectionId]);
  const activeViewKey = useShell((state) => state.activeView[sectionId]);
  const snapshot = useShell((state) => state.snapshot);
  const counts = useBadges((state) => state.counts);
  const setActiveTab = useShell((state) => state.setActiveTab);
  const visible = useMemo(() => pages.filter((page) => !page.hidden), [pages]);
  const fixed: TabItem[] = [
    ...builtIn.map((tab) => ({ id: tab.id, label: tab.label })),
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
    ...opened.map((view) => ({ id: viewKey(view), label: view.label, closable: true })),
  ];
  const openedView = opened.find((view) => viewKey(view) === activeViewKey);
  const fixedId = fixed.some((tab) => tab.id === activeTab) ? activeTab : fixed[0]?.id;
  const activeId = openedView ? viewKey(openedView) : fixedId;
  // L’onglet affiché par défaut est retenu : réordonner ou déplacer les onglets ne change pas la page ouverte.
  useEffect(() => {
    if (!openedView && fixedId && fixedId !== activeTab) setActiveTab(sectionId, fixedId);
  }, [openedView, fixedId, activeTab, sectionId, setActiveTab]);
  const builtInTab = openedView ? undefined : builtIn.find((tab) => tab.id === activeId);
  const page = openedView
    ? (pages.find((candidate) => candidate.reference === openedView.page) ??
      (snapshot ? findPage(snapshot, openedView.page)?.page : undefined))
    : visible.find((candidate) => candidate.reference === activeId);
  const frameView = openedView ? { ...openedView, section: sectionId } : null;
  // Le panneau de droite n’existe que si la page en déclare un ET qu’un élément est choisi (publié par la page) ou
  // ouvert dans un onglet. Sinon, ni colonne ni bouton : pas de « Sélectionnez… » dans un panneau vide.
  const selected = useHasSelection(page?.reference);
  const panel =
    page?.panel && !page.panel.hidden && !page.panel.missing && (selected || openedView) ? page.panel : null;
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
  const main = useRef<HTMLDivElement>(null);
  const live = Boolean(page && !builtInTab && !waiting);
  // Les pages visitées restent montées, masquées : y revenir les retrouve telles quelles (`keptPages.ts`).
  const keptRef = useRef<KeptState>(emptyKept());
  const shownKey = live && page ? (activeId ?? page.reference) : null;
  const kept = keepPage(
    keptRef.current,
    live && page && shownKey ? { key: shownKey, page, view: frameView } : null,
    snapshot,
  );
  keptRef.current = kept;

  const actions: Action[] =
    live && page ? [...(agentBar?.actions ?? []), ...frameActions(page.reference, described)] : [];
  // Renommer, déplacer… visent la page de l’onglet fixe, pas un onglet ouvert sur un élément.
  if (live && page && pageActions && !openedView) actions.push(...pageActions(page.reference));

  const body = builtInTab ? (
    builtInTab.render?.()
  ) : waiting ? (
    <EmptyState
      title={t.shell.waitingAccount}
      description={waiting}
      action={
        <Button
          variant="primary"
          // Ouvre la fiche du module de la section, dans la page Modules : ses comptes s’y règlent.
          onPress={() => openModules({ module: sectionId.split("/")[0] ?? "" })}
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
              void openPageWindow(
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
              ).catch(windowError);
            }}
          />
        ) : null}
        {page && !builtInTab && renderPageTools ? renderPageTools(page, main) : null}
        {notificationCenter}
      </>
    ),
    detail,
    isDetailOpen: page && panelHidden !== undefined ? !panelHidden : undefined,
    onDetailOpenChange: page ? (isOpen: boolean) => setPanelVisible(page.reference, isOpen) : undefined,
    main: (
      <Stack rootRef={main} fill>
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
        {body ? <Stack fill>{body}</Stack> : null}
      </Stack>
    ),
  };
}

function agentCounts(summary: AgentSummary) {
  return (
    summary.counts ?? {
      attention: summary.state === "attention" ? summary.count : 0,
      working: summary.state === "working" ? summary.count : 0,
      unread: summary.state === "done" ? summary.count : 0,
    }
  );
}

/**
 * Libellé de l’entrée Agent : les réponses attendues, l’activité en cours, puis les conversations à consulter,
 * chacun s’il y a lieu.
 */
export function agentEntryLabel(summary: AgentSummary | undefined): string {
  const t = messages().shell;
  if (!summary) return t.agent;
  const counts = agentCounts(summary);
  return [
    t.agent,
    counts.attention ? t.answersAwaited(counts.attention) : "",
    counts.working ? t.activityRunning : "",
    counts.unread ? t.toRead(counts.unread) : "",
  ]
    .filter(Boolean)
    .join(" · ");
}

/** Identifiants de la navigation : une section, une entrée de zone, l’agent ou une de ses conversations. */
const navId = {
  section: (id: string) => `section:${id}`,
  entry: (page: string, entry: string) => `entry:${page}\u0000${entry}`,
  /** Entrée d’une section créée par un module : la clé de sa zone (`section:<module>/<id>`) et l’entrée. */
  sectionEntry: (zone: string, entry: string) => `sentry:${zone}\u0000${entry}`,
  agent: "agent",
  modules: "modules",
  conversation: (id: string) => `agent:${id}`,
  /** Conversation d’une page, ou nœud d’un document de page (`documentRowId`). */
  pageConversation: (id: string) => `pconv:${id}`,
  activity: "activity",
};

/** Teintes des entrées fixes du bas (D-466). */
const FIXED_HUES = { agent: "steel", modules: "violet", activity: "blue" } as const;

type Rename = (title: string, initial: string, apply: (value: string) => void) => void;

/** Une ligne de zone, en sous-page de la section : compteur, ou activité pour une entrée au travail. */
function zoneItem(id: string, row: ZoneRow, onAction: (action: string) => void) {
  const actions = (row.actions ?? []).slice(0, 2).map((action) => ({
    icon: <NamedIcon name={action.icon} size={14} />,
    label: `${action.label} ${row.label}`,
    onPress: () => onAction(action.id),
  }));
  return (
    <Sidebar.Item
      key={id}
      id={id}
      label={row.label}
      count={row.badge ? row.badge : undefined}
      indicator={!row.badge && (row.status === "running" || row.status === "waiting") ? "activity" : undefined}
      actions={actions.length ? actions : undefined}
    />
  );
}

/**
 * Entrée d’une section, avec les entrées de zone de ses pages visibles en sous-pages, dans l’ordre de ses onglets.
 * `Sidebar` lit les options de ses enfants directs : l’élément est rendu tel quel, sans composant intermédiaire.
 */
function sectionItem(
  section: ResolvedSection,
  {
    zones,
    counts,
    menu,
    rename,
    hue,
  }: {
    hue: SectionColor;
    zones: Record<string, MenuZone>;
    counts: Record<string, number>;
    menu: ReactNode;
    rename: Rename;
  },
) {
  const entries = section.pages
    .filter((page) => !page.hidden && zones[page.reference]?.entries.length)
    .flatMap((page) =>
      orderedEntries(zones[page.reference]).map((entry) =>
        zoneItem(navId.entry(page.reference, entry.id), entry, (action) => {
          if (action !== "rename") return runZoneAction(page.reference, entry, action);
          rename(messages().shell.renameNamed(entry.label), entry.label, (value) => {
            const next = value.trim();
            if (next && next !== entry.label) runZoneAction(page.reference, entry, "rename", next);
          });
        }),
      ),
    );
  const count = sectionCount(counts, section.pages);
  return (
    <Sidebar.Item
      key={section.id}
      id={navId.section(section.id)}
      icon={<SectionIcon section={section} size={16} />}
      hue={hue}
      label={section.label}
      count={count > 0 ? count : undefined}
      actions={[
        {
          icon: <MoreHorizontal size={16} aria-hidden="true" />,
          label: messages().shell.sectionActions(section.label),
          menu,
        },
      ]}
    >
      {entries.length ? entries : undefined}
    </Sidebar.Item>
  );
}

/**
 * Section créée par un module (`menu.addSection`) : un titre repliable (`Sidebar.Section`), avec ses entrées dessous
 * en éléments de navigation. Sans entrée, Socle ne l’affiche pas.
 */
function createdSectionNode(created: CreatedSection, zone: MenuZone | undefined, rename: Rename) {
  const key = sectionZone(created.module, created.id);
  const entries = zone ? orderedEntries(zone) : [];
  return (
    <Sidebar.Section
      key={key}
      id={`created:${created.module}/${created.id}`}
      title={created.title}
      limit={zone?.visible}
    >
      {entries.map((entry) => {
        const actions = (entry.actions ?? []).slice(0, 2).map((action) => ({
          icon: <NamedIcon name={action.icon} size={14} />,
          label: `${action.label} ${entry.label}`,
          onPress: () => {
            if (action.id !== "rename") return runZoneAction(key, entry, action.id);
            rename(messages().shell.renameNamed(entry.label), entry.label, (value) => {
              const next = value.trim();
              if (next && next !== entry.label) runZoneAction(key, entry, "rename", next);
            });
          },
        }));
        return (
          <Sidebar.Item
            key={entry.id}
            id={navId.sectionEntry(key, entry.id)}
            // Un élément de navigation a toujours une icône : celle de l’entrée, sinon un point.
            icon={<NamedIcon name={entry.icon ?? "dot"} size={16} />}
            label={entry.label}
            count={entry.badge ? entry.badge : undefined}
            indicator={
              !entry.badge && (entry.status === "running" || entry.status === "waiting") ? "activity" : undefined
            }
            actions={actions.length ? actions : undefined}
          />
        );
      })}
    </Sidebar.Section>
  );
}

/** Conversations montrées par section de page avant « Afficher plus », comme les sections d’agents de OneApp. */
const PAGE_CONVERSATIONS_VISIBLE = 8;

export function AppShell({
  agent,
  agentTitle,
  agentActions,
  agentDetail,
  agentZone,
  pageConversations,
  settingsTabs,
  renderAgentPanel,
  renderPageTools,
  renderAgentPage,
  agentSummary,
  agentAvailable = true,
}: {
  /** Contenu de la page Agent. */
  agent: ReactNode;
  /** Nom de la conversation ouverte : le nom de la page Agent dans la barre du haut. */
  agentTitle?: string;
  /** Actions de la conversation ouverte, dans la barre du haut. */
  agentActions?: ReactNode;
  /** Panneau de détail de la page Agent : les détails de la conversation ouverte (bouton de la barre du haut, Mod+.). */
  agentDetail?: ReactNode;
  /**
   * Faux quand aucun agent (Claude Code, Codex, OpenCode) n’est installé : la page Agent laisse la place à la
   * première section, ou à un mot qui dit quoi installer. `null` pendant la vérification : l’entrée Agent reste cachée
   * et la page Agent attend, sans rien afficher, d’être confirmée ou remplacée.
   */
  agentAvailable?: boolean | null;
  /** Conversations qui attendent l’utilisateur, travaillent ou sont à lire. */
  agentSummary?: AgentSummary;
  /** Conversations rangées sous l’entrée Agent. */
  agentZone?: AgentZone;
  /** Conversations des pages, une section par page, sous la zone Alfred. */
  pageConversations?: PageConversationZones;
  /** Rubriques intégrées des Réglages ; les pages de l’espace placées dans les Réglages s’y ajoutent. */
  settingsTabs: BuiltInTab[];
  renderAgentPanel?: AgentPanelRenderer;
  renderAgentPage?: AgentPageRenderer;
  renderPageTools?: PageToolsRenderer;
}) {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const recent = useShell((state) => state.recentSpaces);
  const home = useShell((state) => state.info?.home);
  const shown = useShell((state) => state.view);
  const behind = useShell((state) => state.behind);
  const settingsOpen = shown.kind === "settings";
  // Les Réglages s’ouvrent par-dessus : la vue d’où ils ont été ouverts reste affichée derrière.
  const view: View = settingsOpen ? behind : shown;
  const setView = useShell((state) => state.setView);
  const agentOrder = useShell((state) => state.agentOrder);
  const setAgentOrder = useShell((state) => state.setAgentOrder);
  const activeTabs = useShell((state) => state.activeTab);
  const activeEntry = useShell((state) => state.activeEntry);
  const pageConversation = useShell((state) => state.pageConversation);
  const zones = useMenuZones((state) => state.zones);
  const badgeCounts = useBadges((state) => state.counts);
  const editor = useNavigationEditor();
  const spaces = useSpaceActions();
  useEffect(() => startBadges(), []);
  useEffect(() => startMenuZones(), []);
  useEffect(() => startOpenViews(), []);
  const sections = useMemo(() => (snapshot?.sections ?? []).filter((section) => !section.hidden), [snapshot]);
  const activityTab = useActivityView((state) => state.tab);
  // Les éléments en échec, sur l’entrée Activité ; un échec de partage notifie même page fermée.
  const activityAttention = useActivityAttention();

  const hueOf = useMemo(() => sectionHues(sections), [sections]);
  const current = view.kind === "section" ? sections.find((section) => section.id === view.id) : undefined;
  const wanted: View = view.kind === "section" && !current ? { kind: "agent" } : view;
  // Sans agent installé, la page Agent n’existe pas : la première section s’affiche à sa place.
  const fallback = sections[0];
  // Profil utilisateur : ni Agent (Alfred), ni Plugins, ni Activité ; la première section s’affiche à leur place,
  // sinon l’accueil vide de l’utilisateur (sur la vue Agent).
  const creator = useIsCreator();
  const creatorOnly = !creator && (wanted.kind === "agent" || wanted.kind === "modules" || wanted.kind === "activity");
  const effective: View =
    ((wanted.kind === "agent" && agentAvailable === false) || creatorOnly) && fallback
      ? { kind: "section", id: fallback.id }
      : creatorOnly
        ? { kind: "agent" }
        : wanted;
  const shownSection =
    effective.kind === "section" ? sections.find((section) => section.id === effective.id) : undefined;

  const frame = useSectionFrame({
    title: shownSection?.label ?? t.shell.agent,
    sectionId: shownSection?.id ?? "agent",
    pages: shownSection?.pages ?? [],
    waiting: shownSection?.waiting,
    renderAgentPanel,
    renderAgentPage,
    renderPageTools,
    pageActions: shownSection ? (reference) => editor.pageActions(reference, shownSection.id) : undefined,
  });
  const modulesFrame = useModulesFrame();
  useViewTiming(effective.kind === "section" ? `section:${effective.id}` : effective.kind);

  if (!snapshot) return null;

  // Élément sélectionné : l’entrée de zone ouverte, sinon la section ; la conversation ouverte, sinon l’agent.
  let selectedId = effective.kind === "activity" ? navId.activity : navId.agent;
  if (effective.kind === "section" && shownSection) {
    const page = activeTabs[shownSection.id];
    const opened = page ? activeEntry[page] : undefined;
    selectedId = !opened
      ? navId.section(shownSection.id)
      : opened.zone.startsWith(SECTION_ZONE)
        ? navId.sectionEntry(opened.zone, opened.id)
        : navId.entry(opened.zone, opened.id);
  } else if (effective.kind === "modules") {
    selectedId = navId.modules;
  } else if (effective.kind === "agent" && agentZone?.activeId) {
    selectedId = navId.conversation(agentZone.activeId);
  }
  // Page qui montre une conversation choisie dans sa section du menu : la conversation est sélectionnée.
  if (effective.kind === "section" && shownSection && selectedId === navId.section(shownSection.id)) {
    const page = activeTabs[shownSection.id];
    const conversation = page ? pageConversation[page] : undefined;
    if (conversation && pageConversations?.sections.some((section) => section.reference === page))
      selectedId = navId.pageConversation(conversation);
  }

  const select = (id: string) => {
    if (id === navId.agent) return setView({ kind: "agent" });
    if (id === navId.modules) return setView({ kind: "modules" });
    if (id === navId.activity) return setView({ kind: "activity" });
    if (id.startsWith("agent:")) {
      agentZone?.onOpen(id.slice("agent:".length));
      return setView({ kind: "agent" });
    }
    if (id.startsWith("pconv:")) {
      const rowId = id.slice("pconv:".length);
      // Le nœud d’un document ouvre sa conversation la plus en vue.
      const row = pageConversations?.sections
        .flatMap((section) => section.rows)
        .find((candidate) => candidate.id === rowId && candidate.document !== undefined);
      return pageConversations?.onOpen(row?.children?.[0]?.id ?? rowId);
    }
    if (id.startsWith("section:")) {
      const sectionId = id.slice("section:".length);
      const section = sections.find((candidate) => candidate.id === sectionId);
      // L’entrée de la section ouvre ses pages sans entrée de zone.
      useShell.getState().clearEntries((section?.pages ?? []).map((page) => page.reference));
      return setView({ kind: "section", id: sectionId });
    }
    if (id.startsWith("sentry:")) {
      const [zone = "", entryId] = id.slice("sentry:".length).split("\u0000");
      const entry = zones[zone]?.entries.find((candidate) => candidate.id === entryId);
      if (!entry) return;
      // La page de l’entrée (ou celle de la section) s’ouvre avec l’entrée, dans la section du menu qui la montre.
      openZoneEntry(zone, entry);
      const target = entryTarget(zone, entry);
      const section = sections.find((candidate) => candidate.pages.some((page) => page.reference === target));
      if (section) setView({ kind: "section", id: section.id });
      return;
    }
    if (id.startsWith("entry:")) {
      const [zonePage = "", entryId] = id.slice("entry:".length).split("\u0000");
      const entry = zones[zonePage]?.entries.find((candidate) => candidate.id === entryId);
      if (!entry) return;
      openZoneEntry(zonePage, entry);
      // La page de l’entrée s’ouvre dans sa section.
      const target = entryTarget(zonePage, entry);
      const section = sections.find((candidate) => candidate.pages.some((page) => page.reference === target));
      if (section) setView({ kind: "section", id: section.id });
    }
  };

  const counts = agentSummary ? agentCounts(agentSummary) : { attention: 0, working: 0, unread: 0 };
  const agentCount = counts.attention + counts.unread;
  const agentItem =
    agentAvailable === true ? (
      <Sidebar.Item
        id={navId.agent}
        icon={<Bot size={16} aria-hidden="true" />}
        hue={FIXED_HUES.agent}
        label={t.shell.agent}
        key={navId.agent}
        tabbar
        count={agentCount > 0 ? agentCount : undefined}
        indicator={agentCount === 0 && counts.working > 0 ? "activity" : undefined}
      />
    ) : null;

  const modulesItem = (
    <Sidebar.Item
      key={navId.modules}
      id={navId.modules}
      icon={<Boxes size={16} aria-hidden="true" />}
      hue={FIXED_HUES.modules}
      label={t.shell.plugins}
      tabbar
    />
  );

  const activityItem = (
    <Sidebar.Item
      key={navId.activity}
      id={navId.activity}
      icon={<Activity size={16} aria-hidden="true" />}
      hue={FIXED_HUES.activity}
      label={t.shell.activity}
      tabbar
      count={activityAttention > 0 ? activityAttention : undefined}
    />
  );

  const renameConversation = (row: ZoneRow, zone: ConversationZone) =>
    editor.rename(t.shell.renameNamed(row.label), row.label, (value) => {
      const next = value.trim();
      if (next && next !== row.label) zone.onAction(row.id, "rename", next);
    });

  /**
   * Une conversation, et ses délégués en enfants (un seul niveau, D-056), comme une ligne de la section Agents de
   * OneApp : une seule ligne, l’icône d’état en tête (D-626, D-628), le titre, puis l’étiquette grise (le délégué resté
   * en haut y dit de qui) ; au survol, Renommer et Archiver. La
   * fenêtre d’une conversation ajoute « Ouvrir dans une fenêtre » : Renommer reste seul avant le « … », qui porte les
   * deux autres. `Sidebar` lit les options de ses enfants directs : les éléments sont rendus tels quels.
   */
  const conversationItem = (row: ConversationRow, zone: ConversationZone, toId = navId.conversation) => {
    const quick = (action: { id: string; label: string; icon: string }) => ({
      icon: <NamedIcon name={action.icon} size={14} />,
      label: `${action.label} ${row.label}`,
      onPress: () => (action.id === "rename" ? renameConversation(row, zone) : zone.onAction(row.id, action.id)),
    });
    const menu = row.actions?.some((action) => action.id === "window");
    const quickActions = row.actions?.filter((action) => !menu || action.id === "rename").map(quick);
    return (
      <Sidebar.TreeItem
        key={row.id}
        id={toId(row.id)}
        title={row.label}
        subtitle={row.details}
        compact
        state={row.state}
        meta={row.meta}
        // Une coordinatrice s’ouvre dépliée quand un délégué attend une réponse ou a échoué, comme dans OneApp
        // (D-420) ; un document de page, toujours. Si l’utilisateur la replie, Socle mémorise son choix.
        defaultExpanded={Boolean(row.expanded)}
        quickActions={quickActions}
        actions={
          menu
            ? row.actions
                ?.filter((action) => action.id !== "rename")
                .map((action) => (
                  <DropdownMenu.Item
                    key={action.id}
                    label={action.label}
                    icon={<NamedIcon name={action.icon} size={16} />}
                    onAction={() => zone.onAction(row.id, action.id)}
                  />
                ))
            : undefined
        }
      >
        {row.children?.length ? row.children.map((child) => conversationItem(child, zone, toId)) : undefined}
      </Sidebar.TreeItem>
    );
  };

  /** « Trier » du titre des sections de conversations, toujours visible, comme le filtre de OneApp (D-625). */
  const orderAction = {
    icon: <ListFilter size={14} aria-hidden="true" />,
    label: t.shell.sortConversations,
    pinned: true,
    menu: (
      <DropdownMenu.Section
        title={t.shell.conversationOrder.title}
        selectionMode="single"
        selectedKeys={[agentOrder]}
        onSelectionChange={(keys) => {
          const [key] = keys;
          if (key === "created" || key === "activity") setAgentOrder(key);
        }}
      >
        <DropdownMenu.Item id="created" label={t.shell.conversationOrder.created} />
        <DropdownMenu.Item id="activity" label={t.shell.conversationOrder.activity} />
      </DropdownMenu.Section>
    ),
  };

  const sidebar = (
    <Sidebar
      selectedId={selectedId}
      onSelectionChange={select}
      // Un tableau, pas un fragment : `Sidebar` lit ses entrées fixes une à une (clavier, barre d’onglets mobile).
      footer={creator ? [agentItem, modulesItem, activityItem] : []}
      workspace={
        <Sidebar.Workspace
          workspaces={spaceList(recent, snapshot).map((space) => ({ id: space.path, name: space.name }))}
          currentId={snapshot.path}
          isDisabled={spaces.busy}
          onChange={(path) => void spaces.open(path, undefined, true)}
          actions={
            <>
              <DropdownMenu.Item label={t.shell.openOtherFolder} onAction={spaces.openOther} />
              <DropdownMenu.Item label={t.shell.createSpace} onAction={spaces.create} />
            </>
          }
        />
      }
      account={<Sidebar.Account name={accountName(home)} onSettings={() => setView({ kind: "settings" })} />}
    >
      {sections.map((section) =>
        sectionItem(section, {
          zones,
          counts: badgeCounts,
          menu: editor.sectionMenu(section.id),
          rename: editor.rename,
          hue: hueOf(section),
        }),
      )}
      {(snapshot.createdSections ?? []).map((created) =>
        createdSectionNode(created, zones[sectionZone(created.module, created.id)], editor.rename),
      )}
      {creator && agentAvailable === true && agentZone?.rows.length ? (
        <Sidebar.Section
          id="agent-conversations"
          title={t.shell.alfredConversations}
          limit={agentZone.visible}
          // « + » au survol du titre : nouvelle conversation, comme Ctrl+N (D-392) ; puis « Trier », épinglé.
          actions={
            agentZone.onNew
              ? [
                  {
                    icon: <Plus size={14} aria-hidden="true" />,
                    label: t.shell.newConversation,
                    onPress: agentZone.onNew,
                  },
                  orderAction,
                ]
              : [orderAction]
          }
        >
          {agentZone.rows.map((row) => conversationItem(row, agentZone))}
        </Sidebar.Section>
      ) : null}
      {pageConversations?.sections.map((section) => (
        <Sidebar.Section
          key={section.reference}
          id={`page-conversations:${section.reference}`}
          title={section.title}
          limit={PAGE_CONVERSATIONS_VISIBLE}
          actions={[orderAction]}
        >
          {section.rows.map((row) => conversationItem(row, pageConversations, navId.pageConversation))}
        </Sidebar.Section>
      ))}
    </Sidebar>
  );

  const agentPage = !creator ? (
    <EmptyState
      title={t.shell.userEmptyTitle}
      description={t.shell.userEmptyDescription}
      action={
        <Button
          onPress={() => {
            const shell = useShell.getState();
            shell.setView({ kind: "settings" });
            shell.setActiveTab(SETTINGS_SECTION, "plugins:catalog");
          }}
        >
          {t.shell.userEmptyAction}
        </Button>
      }
    />
  ) : agentAvailable === null ? null : agentAvailable ? (
    agent
  ) : (
    <EmptyState
      title={t.shell.noAgentTitle}
      description={t.shell.noAgentDescription}
      action={
        <Button
          onPress={() => {
            const shell = useShell.getState();
            shell.setView({ kind: "settings" });
            shell.setActiveTab(SETTINGS_SECTION, "agents");
          }}
        >
          {t.shell.checkInSettings}
        </Button>
      }
    />
  );

  const onAgent = effective.kind === "agent";
  const onModules = effective.kind === "modules";
  const onActivity = effective.kind === "activity";
  const onSection = !onAgent && !onModules && !onActivity;
  // L’icône et la teinte de l’entrée ouverte, reprises avant le nom de la page (D-466).
  const pageIcon = onAgent ? (
    <Bot size={16} aria-hidden="true" />
  ) : onModules ? (
    <Boxes size={16} aria-hidden="true" />
  ) : onActivity ? (
    <Activity size={16} aria-hidden="true" />
  ) : shownSection ? (
    <SectionIcon section={shownSection} size={16} />
  ) : undefined;
  const pageHue = onAgent
    ? FIXED_HUES.agent
    : onModules
      ? FIXED_HUES.modules
      : onActivity
        ? FIXED_HUES.activity
        : shownSection && hueOf(shownSection);
  return (
    <>
      <SocleShell
        sidebar={sidebar}
        pageIcon={pageIcon}
        pageHue={pageHue}
        pageTitle={
          onAgent
            ? (creator && agentAvailable && agentTitle) || t.shell.agent
            : onModules
              ? t.shell.plugins
              : onActivity
                ? t.shell.activity
                : frame.pageTitle
        }
        views={onModules ? modulesFrame.views : onActivity ? activityViews(t) : onSection ? frame.views : undefined}
        activeView={
          onModules ? modulesFrame.activeView : onActivity ? activityTab : onSection ? frame.activeView : undefined
        }
        onViewChange={
          onModules
            ? modulesFrame.onViewChange
            : onActivity
              ? (id) => useActivityView.getState().set({ tab: id as ActivityTab })
              : onSection
                ? frame.onViewChange
                : undefined
        }
        onViewClose={onSection ? frame.onViewClose : undefined}
        actions={
          onSection ? (
            frame.actions
          ) : (
            <>
              {onAgent && agentAvailable && creator ? agentActions : null}
              {notificationCenter}
            </>
          )
        }
        history={false}
      >
        {/* Panneau de droite : zone droite d’un Workspace de socle-ui (D-598), à la place du panneau de détail. */}
        {detailZone({
          id: onAgent
            ? "agent"
            : onModules
              ? "modules"
              : onActivity
                ? "activity"
                : (frame.panelKey ?? `section:${shownSection?.id ?? ""}`),
          detail: onAgent
            ? agentAvailable && creator
              ? agentDetail
              : undefined
            : onModules
              ? modulesFrame.detail
              : onActivity
                ? undefined
                : frame.detail,
          ...detailOpen(onSection ? frame : onModules ? modulesFrame : undefined),
          children: (
            <>
              {onAgent ? agentPage : null}
              {onModules ? (
                <Suspense fallback={null}>
                  <ModulesView />
                </Suspense>
              ) : null}
              {onActivity ? (
                <Suspense fallback={null}>
                  <ActivityPage />
                </Suspense>
              ) : null}
              {/* Toujours monté : les pages gardées d’une section survivent à un passage par l’Agent. */}
              <Stack hidden={!onSection || !shownSection} fill>
                {frame.main}
              </Stack>
            </>
          ),
        })}
      </SocleShell>
      {settingsOpen ? (
        <Suspense fallback={null}>
          <SettingsModal
            tabs={settingsTabs}
            modules={snapshot.modules}
            pages={snapshot.settingsPages}
            onClose={() => useShell.getState().closeSettings()}
          />
        </Suspense>
      ) : null}
      {editor.elements}
      {spaces.elements}
    </>
  );
}

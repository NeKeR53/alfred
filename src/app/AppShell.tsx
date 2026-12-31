/**
 * Coquille d’Alfred sur `AppShell` et `Sidebar` de socle-ui.
 *
 * - Menu de gauche : la recherche (palette de commandes), une entrée par section (icône, compteur, menu « … »), les entrées de zone de ses pages en
 *   sous-pages, puis, calée en bas, la section « Agents » : Alfred en haut, puis les autres agents, chacun dans un
 *   carré à sa couleur, et un « + » qui crée une fiche (AP-15, AP-107) ; en
 *   pied, Création et Activité pour un créateur, l’espace de travail ouvert et le compte, qui ouvre les Réglages.
 * - Barre du haut : nom de la section, ou carré et nom de l’agent puis sa fiche, onglets de ses pages (vues fixes) puis onglets ouverts sur un élément
 *   (`views.open`, fermables, D-021), actions de la page (`ActionBar` zone `topbar`),
 *   outils de la coquille et cloche du centre de notifications. Le mode « données d’exemple » se dit par un encart en
 *   haut de la page (D-253).
 * - Panneau de droite : le panneau déclaré par la page, ou la conversation d’agent qu’elle a lancée.
 */
import "./register";
import { Activity, Boxes, Plus } from "lucide-react";
import { lazy, type ReactNode, Suspense, useEffect } from "react";
import { ActionBar, Button, DropdownMenu, EmptyState, ErrorBoundary, Sidebar, AppShell as SocleShell } from "socle-ui";
import { useActivityAttention } from "../features/activity/useTracked";
import { ModulesView, useModulesFrame } from "../features/modules/page/ModulesPage";
import { useNavigationEditor } from "../features/navigation/navigationEditing";
import { usePalette } from "../features/palette/store";
import { useIsCreator } from "../features/profile/profile";
import { ALFRED_AGENT } from "../features/roster/store";
import { spaceList, useSpaceActions } from "../features/space/spaceActions";
import { useT } from "../i18n";
import { accountName } from "../shell/accountName";
import { startBadges, useBadges } from "../shell/badges";
import { useBuiltInTopBar } from "../shell/builtInTopBar";
import { type DetailTabs, detailOpen, detailZone } from "../shell/DetailZone";
import { listIcon, SectionIcon } from "../shell/icons";
import { entryTarget, SECTION_ZONE, sectionZone, startMenuZones, useMenuZones } from "../shell/menuZones";
import { type ActivityTab, activityViews, useActivityView } from "../shell/openActivity";
import { openSettings } from "../shell/openSettings";
import { startOpenViews } from "../shell/openViews";
import { openZoneEntry } from "../shell/PageZones";
import { useViewTiming } from "../shell/performance/navigationTiming";
import { sectionHues } from "../shell/sectionHues";
import { useShortcutKeys } from "../shell/shortcuts";
import { useShell, type View } from "../shell/store";
import type { AgentPageRenderer, AgentPanelRenderer, AgentZone, BuiltInTab, PageToolsRenderer } from "../shell/types";
import { notificationCenter, useSectionFrame } from "./SectionFrame";
import {
  agentEntryIcon,
  agentHue,
  agentSigns,
  createdSectionNode,
  FIXED_HUES,
  navId,
  sectionItem,
} from "./sidebarItems";

export type {
  AgentPageRenderer,
  AgentPanelRenderer,
  AgentZone,
  BuiltInTab,
  PageToolsRenderer,
} from "../shell/types";

// Pages et modale chargées à leur ouverture : le bundle du démarrage ne les porte pas.
const ActivityPage = lazy(() => import("../features/activity/ActivityPage").then((m) => ({ default: m.ActivityPage })));
const NewAgentPage = lazy(() => import("../features/agentSettings/NewAgentPage"));

// Hors du composant : toujours le même élément, que la coquille ne redessine pas.
const modulesPage = (
  <ErrorBoundary>
    <Suspense fallback={null}>
      <ModulesView />
    </Suspense>
  </ErrorBoundary>
);
const activityPage = (
  <ErrorBoundary>
    <Suspense fallback={null}>
      <ActivityPage />
    </Suspense>
  </ErrorBoundary>
);
const newAgentPage = (
  <ErrorBoundary>
    <Suspense fallback={null}>
      <NewAgentPage />
    </Suspense>
  </ErrorBoundary>
);
const SettingsModal = lazy(async () => {
  const { loadFirstView, SettingsModal } = await import("./SettingsModal");
  await loadFirstView();
  return { default: SettingsModal };
});

/** Actualiser de la page Création, remis par son `ListPage` (`builtInTopBar.ts`). */
function BuiltInTopBarActions() {
  const actions = useBuiltInTopBar((state) => state.actions);
  const subject = useBuiltInTopBar((state) => state.subject);
  return actions?.length ? <ActionBar actions={actions} zone="topbar" {...(subject ? { subject } : {})} /> : null;
}

const openPalette = () => usePalette.getState().setOpen(true);

export function AppShell({
  agent,
  agentTitle,
  agentActions,
  agentDetail,
  agentDetailOpen,
  agentDetailTabs,
  agentZone,
  settingsTabs,
  renderAgentPanel,
  renderPageTools,
  renderAgentPage,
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
  /** Ouverture du panneau de détail de la page Agent, quand une vue de module la pilote ; absente, l’état mémorisé. */
  agentDetailOpen?: { isDetailOpen?: boolean; onDetailOpenChange?: (isOpen: boolean) => void };
  /** Onglets en tête du panneau de la page Agent : « Détails », puis les éléments ouverts par l’agent ; absents, aucun. */
  agentDetailTabs?: DetailTabs;
  /**
   * Faux quand aucun agent (Claude Code, Codex, OpenCode) n’est installé : la page Agent laisse la place à la
   * première section, ou à un mot qui dit quoi installer. `null` pendant la vérification : l’entrée Agent reste cachée
   * et la page Agent attend, sans rien afficher, d’être confirmée ou remplacée.
   */
  agentAvailable?: boolean | null;
  /** Agents de la section « Agents » du menu (AP-15). */
  agentZone?: AgentZone;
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
  const activeEntry = useShell((state) => state.activeEntry);
  const zones = useMenuZones((state) => state.zones);
  const badgeCounts = useBadges((state) => state.counts);
  const editor = useNavigationEditor();
  const spaces = useSpaceActions();
  const paletteKeys = useShortcutKeys("palette");
  useEffect(() => startBadges(), []);
  useEffect(() => startMenuZones(), []);
  useEffect(() => startOpenViews(), []);
  // Toutes les sections s’ouvrent ; le menu ne montre que celles qui n’en sont pas masquées.
  const allSections = snapshot?.sections ?? [];
  const sections = (snapshot?.sections ?? []).filter((section) => !section.hidden);
  const activityTab = useActivityView((state) => state.tab);
  // Les éléments en échec, sur l’entrée Activité ; un échec de partage notifie même page fermée.
  const activityAttention = useActivityAttention();

  const hueOf = sectionHues(sections);
  const current = view.kind === "section" ? allSections.find((section) => section.id === view.id) : undefined;
  const wanted: View = view.kind === "section" && !current ? { kind: "agent" } : view;
  // Sans agent installé, la page Agent n’existe pas : la première section s’affiche à sa place.
  const fallback = sections[0];
  // Profil utilisateur : Alfred, mais ni Création ni Activité (la création des modules) ; Alfred à leur place.
  const creator = useIsCreator();
  const creatorOnly = !creator && (wanted.kind === "modules" || wanted.kind === "activity");
  const asked: View = creatorOnly ? { kind: "agent" } : wanted;
  const effective: View =
    (asked.kind === "agent" || asked.kind === "newAgent") && agentAvailable === false && fallback
      ? { kind: "section", id: fallback.id }
      : asked;
  const shownSection =
    effective.kind === "section" ? allSections.find((section) => section.id === effective.id) : undefined;
  // Le seul onglet de la section affichée : changer de rubrique dans les Réglages ne redessine pas la coquille.
  const openedPage = useShell((state) => (shownSection ? state.activeTab[shownSection.id] : undefined));

  const frame = useSectionFrame({
    title: shownSection?.label ?? t.shell.agent,
    sectionId: shownSection?.id ?? "agent",
    pages: shownSection?.pages ?? [],
    waiting: shownSection?.waiting,
    renderAgentPanel,
    renderAgentPage,
    renderPageTools,
    pageActions: shownSection ? (reference) => editor.pageActions(reference, shownSection.id) : undefined,
    hidden: !shownSection,
  });
  const modulesFrame = useModulesFrame();
  useViewTiming(effective.kind === "section" ? `section:${effective.id}` : effective.kind);

  if (!snapshot) return null;

  // Élément sélectionné : l’entrée de zone ouverte, sinon la section ; l’agent dont le fil est ouvert, sinon Alfred.
  let selectedId = effective.kind === "activity" ? navId.activity : navId.agent(agentZone?.activeAgent ?? ALFRED_AGENT);
  if (effective.kind === "section" && shownSection) {
    const opened = openedPage ? activeEntry[openedPage] : undefined;
    selectedId = !opened
      ? navId.section(shownSection.id)
      : opened.zone.startsWith(SECTION_ZONE)
        ? navId.sectionEntry(opened.zone, opened.id)
        : navId.entry(opened.zone, opened.id);
  } else if (effective.kind === "modules") {
    selectedId = navId.modules;
  } else if (effective.kind === "newAgent") {
    // L’agent n’existe pas encore : aucune entrée du menu n’est la sienne.
    selectedId = "";
  }

  const select = (id: string) => {
    if (id === navId.modules) return setView({ kind: "modules" });
    if (id === navId.activity) return setView({ kind: "activity" });
    if (id.startsWith("agent:")) {
      agentZone?.onOpen(id.slice("agent:".length));
      return setView({ kind: "agent" });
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
      const section = allSections.find((candidate) => candidate.pages.some((page) => page.reference === target));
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
      const section = allSections.find((candidate) => candidate.pages.some((page) => page.reference === target));
      if (section) setView({ kind: "section", id: section.id });
    }
  };

  const modulesItem = (
    <Sidebar.Item
      key={navId.modules}
      id={navId.modules}
      icon={listIcon(Boxes)}
      hue={FIXED_HUES.modules}
      label={t.shell.creation}
      tabbar
    />
  );

  const activityItem = (
    <Sidebar.Item
      key={navId.activity}
      id={navId.activity}
      icon={listIcon(Activity)}
      hue={FIXED_HUES.activity}
      label={t.shell.activity}
      tabbar
      count={activityAttention > 0 ? activityAttention : undefined}
    />
  );

  const agents = agentZone?.agents ?? [];

  const sidebar = (
    <Sidebar
      selectedId={selectedId}
      onSelectionChange={select}
      search={{ onPress: openPalette, shortcut: paletteKeys }}
      // Un tableau, pas un fragment : `Sidebar` lit ses entrées fixes une à une (clavier, barre d’onglets mobile).
      footer={creator ? [modulesItem, activityItem] : undefined}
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
      {/* Section « Agents » (AP-15) : Alfred toujours en haut, puis Builder et les fiches validées, tous au même niveau
          (AP-15). Calée en bas, chacun avec son icône à sa couleur ou son logo, sans fond (AP-107, D-880). Un clic ouvre son fil. */}
      {agentAvailable === true && agents.length ? (
        <Sidebar.Section
          id="agents"
          title={t.shell.agentsSection}
          placement="bottom"
          actions={[{ icon: listIcon(Plus), label: t.shell.newAgent, onPress: () => setView({ kind: "newAgent" }) }]}
        >
          {agents.map((entry) => (
            <Sidebar.Item
              key={entry.id}
              id={navId.agent(entry.id)}
              icon={agentEntryIcon(entry)}
              tile={entry.iconUrl ? "logo" : "hue"}
              hue={agentHue(entry)}
              label={entry.name}
              tabbar={entry.id === ALFRED_AGENT}
              {...agentSigns(entry)}
            />
          ))}
        </Sidebar.Section>
      ) : null}
    </Sidebar>
  );

  const agentPage =
    agentAvailable === null ? null : agentAvailable ? (
      agent
    ) : (
      <EmptyState
        title={t.shell.noAgentTitle}
        description={t.shell.noAgentDescription}
        action={<Button onPress={() => openSettings("modeles")}>{t.shell.checkInSettings}</Button>}
      />
    );

  const onAgent = effective.kind === "agent";
  const onModules = effective.kind === "modules";
  const onActivity = effective.kind === "activity";
  const onNewAgent = effective.kind === "newAgent";
  const onSection = !onAgent && !onModules && !onActivity && !onNewAgent;
  // L’icône et la teinte de l’entrée ouverte, reprises avant le nom de la page (D-466).
  const activeAgent = onAgent
    ? (agents.find((entry) => entry.id === (agentZone?.activeAgent ?? ALFRED_AGENT)) ?? agents[0])
    : undefined;
  const pageIcon = activeAgent ? (
    // L’icône de son entrée dans le menu, anneau compris (AP-107).
    <Sidebar.Mark
      icon={agentEntryIcon(activeAgent)}
      hue={agentHue(activeAgent)}
      logo={Boolean(activeAgent.iconUrl)}
      indicator={agentSigns(activeAgent).indicator}
    />
  ) : onModules ? (
    <Boxes size={16} aria-hidden="true" />
  ) : onActivity ? (
    <Activity size={16} aria-hidden="true" />
  ) : onNewAgent ? (
    <Plus size={16} aria-hidden="true" />
  ) : shownSection ? (
    <SectionIcon section={shownSection} size={16} />
  ) : undefined;
  const pageHue = onAgent
    ? undefined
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
        // Sa fiche, à côté de son nom : elle s’ouvre à droite de son fil, un second clic la ferme (AP-107, AP-108).
        pageSettings={
          activeAgent && agentAvailable && agentZone
            ? {
                onPress: () => agentZone.onToggleProfile(activeAgent.id),
                label: t.shell.agentCard(activeAgent.name),
                isOpen: agentZone.profileOpen,
              }
            : undefined
        }
        pageTitle={
          onAgent
            ? (agentAvailable && agentTitle) || t.shell.agent
            : onModules
              ? t.shell.creation
              : onActivity
                ? t.shell.activity
                : onNewAgent
                  ? t.shell.newAgent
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
              {onAgent && agentAvailable ? agentActions : null}
              {onModules ? <BuiltInTopBarActions /> : null}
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
                : onNewAgent
                  ? "newAgent"
                  : (frame.panelKey ?? `section:${shownSection?.id ?? ""}`),
          detail: onAgent
            ? agentAvailable
              ? agentDetail
              : undefined
            : onModules
              ? modulesFrame.detail
              : onActivity || onNewAgent
                ? undefined
                : frame.detail,
          ...detailOpen(onSection ? frame : onModules ? modulesFrame : onAgent ? agentDetailOpen : undefined),
          ...(onAgent && agentDetailTabs ? { tabs: agentDetailTabs } : {}),
          children: (
            <>
              {/* Une page qui plante au rendu se dit à sa place : le menu et les autres pages restent. */}
              {onAgent ? <ErrorBoundary>{agentPage}</ErrorBoundary> : null}
              {onModules ? modulesPage : null}
              {onActivity ? activityPage : null}
              {onNewAgent ? newAgentPage : null}
              {/* Toujours à cette place : les pages gardées d’une section survivent à un passage par l’Agent. */}
              {frame.main}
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

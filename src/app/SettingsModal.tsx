/**
 * Réglages d’Alfred : `SettingsPage` de Socle dans une fenêtre pleine (D-825). Le menu vient de `settingsTabs`. La page
 * d’un module, et une page qu’un module place dans les Réglages, s’ouvrent dans la rubrique « Modules ».
 *
 * Une vue (rubrique, onglet, page) se décrit par un crochet, chargé à sa première ouverture : seul celui de la vue
 * ouverte tourne, dans une source sans rendu, remontée à chaque changement de vue. Le gabarit, lui, reste monté (socle-ui,
 * D-702) : le menu garde sa position et sa recherche. La source remet ses sections avant le dessin : le gabarit passe
 * d’une vue à l’autre en un rendu, titre et sections ensemble. Le menu et la recherche ne lisent que le registre.
 */
import { MessageCircle } from "lucide-react";
import {
  Component,
  createContext,
  createElement,
  Fragment,
  type ReactNode,
  useContext,
  useEffect,
  useLayoutEffect,
  useState,
} from "react";
import { Modal, type SettingsCategory, type SettingsGroup, SettingsPage } from "socle-ui";
import { create, createStore, type StoreApi, useStore } from "zustand";
import { useInstalledProviders } from "../features/agent/harness/installed";
import { moduleTile } from "../features/modules/moduleTile";
import { askAlfred } from "../features/settings/askAlfred";
import { useRubricCounts } from "../features/settings/counts";
import {
  currentSettingsTab,
  MODULE_SETTINGS_PREFIX,
  MODULES_RUBRIC,
  openModuleSettings,
  openSettings,
  START_RUBRIC,
} from "../features/settings/open";
import { useStartProgress } from "../features/settings/startProgress";
import { loadModulePage, loadSettingsPage, settingsTabs, shownRubrics } from "../features/settings/tabs";
import { useT } from "../i18n";
import type { ModuleSummary, ResolvedPage } from "../lib/types";
import { listIcon, NamedIcon } from "../shell/icons";
import { SETTINGS_SECTION } from "../shell/navigationLayout";
import { isCreator, useShell } from "../shell/store";
import type { BuiltInTab, RubricHook, RubricLoader, RubricView } from "../shell/types";

const NO_MODULES: ModuleSummary[] = [];

/** Ce que les Réglages savent ouvrir. */
interface Known {
  tabs: BuiltInTab[];
  modules: ModuleSummary[];
  /** Pages placées dans les Réglages par les modules. */
  pages: ResolvedPage[];
}

/** Une vue des Réglages. `address` la retrouve : c’est la forme gardée dans `activeTab` (voir `settings/open.ts`). */
interface Place {
  address: string;
  /** Rubrique marquée dans le menu. */
  rubric: string;
  tab?: string;
  load?: RubricLoader;
  /** Ce que reçoit le crochet : un module, une page, ou rien. */
  item: string;
  module?: ModuleSummary;
  page?: ResolvedPage;
}

/** La vue d’une adresse, ou la plus proche : une vue disparue mène à sa rubrique, sinon à la première. */
function placeOf(asked: string | undefined, { tabs, modules, pages }: Known): Place {
  const address = currentSettingsTab(asked ?? "");
  if (address.startsWith(MODULE_SETTINGS_PREFIX)) {
    const item = address.slice(MODULE_SETTINGS_PREFIX.length);
    const module = modules.find((candidate) => candidate.id === item);
    if (module) return { address, rubric: MODULES_RUBRIC, load: loadModulePage, item, module };
  }
  // Une page masquée garde sa place dans l’espace, pas dans les Réglages.
  const page = pages.find((candidate) => candidate.reference === address && !candidate.hidden);
  if (page) return { address, rubric: MODULES_RUBRIC, load: loadSettingsPage, item: address, page };
  const [id, tabId] = address.split(":");
  // « Atelier » n’est là que pour un créateur : le profil se choisit dans « Système ».
  const near = id === "atelier" ? "systeme" : id === "module" ? MODULES_RUBRIC : undefined;
  const rubric = tabs.find((tab) => tab.id === id) ?? tabs.find((tab) => tab.id === near) ?? tabs[0];
  if (!rubric) return { address: "", rubric: "", item: "" };
  const tab = rubric.tabs?.find((candidate) => candidate.id === tabId) ?? rubric.tabs?.[0];
  return tab
    ? { address: `${rubric.id}:${tab.id}`, rubric: rubric.id, tab: tab.id, load: tab.load, item: "" }
    : { address: rubric.id, rubric: rubric.id, load: rubric.load, item: "" };
}

/** Crochets déjà chargés, gardés pour la session : une vue rouverte s’affiche dans le même rendu. */
const useLoadedViews = create<{ views: ReadonlyMap<RubricLoader, RubricHook | "failed"> }>(() => ({
  views: new Map(),
}));
const keepView = (load: RubricLoader, view: RubricHook | "failed" | undefined) =>
  useLoadedViews.setState(({ views }) => {
    const next = new Map(views);
    if (view) next.set(load, view);
    else next.delete(load);
    return { views: next };
  });

async function loadView(load: RubricLoader) {
  if (useLoadedViews.getState().views.has(load)) return;
  try {
    keepView(load, await load());
  } catch (error) {
    console.warn("Rubrique des Réglages non chargée :", error);
    keepView(load, "failed");
  }
}

/** Avant la première ouverture : le code de la vue demandée, pour que la fenêtre se monte une fois, déjà remplie. */
export async function loadFirstView() {
  const state = useShell.getState();
  const tabs = shownRubrics(settingsTabs, {
    creator: isCreator(state),
    finished: useStartProgress.getState().finished,
  });
  const { modules, settingsPages } = state.snapshot ?? { modules: NO_MODULES, settingsPages: [] };
  const { load } = placeOf(state.activeTab[SETTINGS_SECTION], { tabs, modules, pages: settingsPages });
  if (load) await loadView(load);
}

/** Fenêtre ouverte : le code des autres vues, l’une après l’autre, pour qu’un clic n’attende plus rien. */
async function loadOtherViews(tabs: BuiltInTab[]) {
  const loads = tabs.flatMap((tab) => tab.tabs?.map((one) => one.load) ?? tab.load ?? []);
  for (const load of [...loads, loadModulePage, loadSettingsPage]) await loadView(load);
}

/** Ce que montre la vue ouverte : ses sections, ou son état d’attente. */
type OpenView = RubricView & Pick<SettingsCategory, "isLoading" | "hasError" | "onRetry">;
type Shown = { address: string; view: OpenView };

/** Vue remise par la source, lue par le gabarit : un magasin par fenêtre, pour ne redessiner que le gabarit. */
type ViewStore = StoreApi<{ shown?: Shown }>;
const newViewStore = (): ViewStore => createStore(() => ({}));
const ViewStoreContext = createContext(newViewStore());

/** Remet au gabarit ce que montre la vue, avant le dessin : jamais un titre avec les sections d’une autre. */
function usePublishedView(address: string, view: OpenView) {
  const store = useContext(ViewStoreContext);
  const { sections, content, actions, mainSwitch, isLoading, hasError, onRetry } = view;
  useLayoutEffect(
    () =>
      store.setState({
        shown: { address, view: { sections, content, actions, mainSwitch, isLoading, hasError, onRetry } },
      }),
    [store, address, sections, content, actions, mainSwitch, isLoading, hasError, onRetry],
  );
  return null;
}

type SourceProps = { address: string; item: string };

/**
 * Vue décrite par son crochet : un composant par crochet, créé une fois et gardé, pour que le crochet appelé soit
 * toujours le même (règle des hooks, React Compiler).
 */
const describedSources = new WeakMap<RubricHook, (props: SourceProps) => ReactNode>();
function describedSource(useRubric: RubricHook) {
  let Source = describedSources.get(useRubric);
  if (!Source) {
    // biome-ignore lint/correctness/noComponentHookFactories: un composant par crochet de rubrique, créé une seule fois.
    Source = function DescribedSource({ address, item }: SourceProps) {
      const described = useRubric(item);
      return usePublishedView(address, Array.isArray(described) ? { sections: described } : described);
    };
    describedSources.set(useRubric, Source);
  }
  return Source;
}

const NO_SECTIONS: OpenView["sections"] = [];

/** Vue dont le code se charge : le menu, le titre et des squelettes sont déjà là. */
function WaitingSource({ address, load, failed }: { address: string; load?: RubricLoader; failed: boolean }) {
  useEffect(() => {
    if (load && !failed) void loadView(load);
  }, [load, failed]);
  return usePublishedView(address, {
    sections: NO_SECTIONS,
    isLoading: !failed,
    hasError: failed,
    onRetry: () => load && keepView(load, undefined),
  });
}

/** Vue qui plante au rendu : elle le dit à sa place, le menu et les autres rubriques restent. */
class ViewBoundary extends Component<{ address: string; children: ReactNode }, { failed: boolean }> {
  static override contextType = ViewStoreContext;
  declare context: ViewStore;
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override componentDidCatch(error: unknown) {
    console.error("Rubrique des Réglages en échec :", error);
    const onRetry = () => this.setState({ failed: false });
    this.context.setState({
      shown: { address: this.props.address, view: { sections: NO_SECTIONS, hasError: true, onRetry } },
    });
  }

  override render() {
    return this.state.failed ? null : this.props.children;
  }
}

/** Menu : chaque rubrique, sans ses sections, avec ce que la recherche y trouve. */
function menuGroups(
  { tabs, modules, pages }: Known,
  counts: Record<string, number>,
  progress: SettingsCategory["progress"],
  spaceName: string | undefined,
): SettingsGroup[] {
  const groups: SettingsGroup[] = [];
  for (const tab of tabs) {
    const id = tab.group ?? "";
    const entries = tab.searchEntries ?? [];
    const category: SettingsCategory = {
      id: tab.id,
      label: tab.label,
      icon: tab.icon,
      keywords: tab.keywords,
      count: counts[tab.id],
      progress: tab.id === START_RUBRIC ? progress : undefined,
      searchEntries:
        tab.id === MODULES_RUBRIC
          ? [
              ...entries,
              ...modules.map((module) => ({
                id: `${MODULE_SETTINGS_PREFIX}${module.id}`,
                label: module.name || module.id,
                keywords: [module.id],
                onSelect: () => openModuleSettings(module.id),
              })),
              ...pages
                .filter((page) => !page.hidden)
                .map((page) => ({
                  id: page.reference,
                  label: page.title,
                  onSelect: () => openSettings(page.reference),
                })),
            ]
          : entries,
      sections: [],
      ...(tab.tabs
        ? {
            tabs: tab.tabs.map(({ id: one, label }) => ({ id: one, label })),
            // Aussi appelé par la recherche, pour un réglage d’un onglet d’une autre rubrique.
            onTabChange: (one: string) => useShell.getState().setActiveTab(SETTINGS_SECTION, `${tab.id}:${one}`),
          }
        : {}),
    };
    const last = groups[groups.length - 1];
    if (last?.id === id) last.categories.push(category);
    // Le groupe de l’espace porte son nom : on voit tout de suite ce qui change avec lui.
    else
      groups.push({
        id,
        title: id === "space" ? (spaceName ?? tab.groupTitle) : tab.groupTitle,
        categories: [category],
      });
  }
  return groups;
}

/** Menu avec la vue montrée dans sa rubrique. */
const withView = (
  groups: SettingsGroup[],
  { address, rubric, tab }: Place,
  { sections, content, actions, ...view }: OpenView,
  page: SettingsCategory["page"],
): SettingsGroup[] =>
  groups.map((group) => ({
    ...group,
    categories: group.categories.map((category) =>
      category.id === rubric
        ? {
            ...category,
            ...view,
            activeTab: tab,
            // Les boutons d’une page se placent à côté de son titre.
            ...(page ? { page: { ...page, actions } } : { page, actions }),
            // Une section n’est jamais la même d’une vue à l’autre : son identifiant porte celui de la vue.
            sections: sections.map((section) => ({ ...section, id: `${page ? address : rubric}/${section.id}` })),
            ...(content === undefined ? {} : { content: <Fragment key={address}>{content}</Fragment> }),
          }
        : category,
    ),
  }));

/** Page d’un élément de « Modules » : un module, ou une page qu’il place dans les Réglages. */
function useSubPage({ module, page }: Place, modules: ModuleSummary[]): SettingsCategory["page"] {
  const t = useT();
  const sections = useShell((state) => state.snapshot?.sections);
  if (module)
    return {
      id: module.id,
      title: module.name || module.id,
      ...moduleTile(module.id, sections),
      backLabel: t.rubrics.labels.modules,
      onBack: () => openSettings(MODULES_RUBRIC),
    };
  if (!page) return undefined;
  const { icon, hue } = moduleTile(page.module, sections);
  return {
    id: page.reference,
    title: page.title,
    icon: page.icon ? <NamedIcon name={page.icon} size={16} /> : icon,
    hue,
    backLabel: modules.find((candidate) => candidate.id === page.module)?.name || page.module,
    onBack: () => openModuleSettings(page.module),
  };
}

/** Avancée de « Premiers pas », comptée dans l’espace ouvert seulement. */
function useStartCount(space: string | undefined) {
  const progress = useStartProgress((state) => state.progress);
  return progress && progress.space === space ? { done: progress.done, total: progress.total } : undefined;
}

/** Menu, tenu à part de la vue ouverte : une réponse dans la rubrique ne le recalcule pas. */
function useMenuGroups(known: Known): SettingsGroup[] {
  const spaceName = useShell((state) => state.snapshot?.name);
  const spacePath = useShell((state) => state.snapshot?.path);
  const counts = useRubricCounts();
  const progress = useStartCount(spacePath);
  return menuGroups(known, counts, progress, spaceName);
}

/**
 * Gabarit des Réglages, monté une seule fois : il suit la vue remise par la source, pas la vue demandée. Un clic dans le
 * menu le rend donc une fois, avec le titre et les sections de la nouvelle vue.
 */
function ShownSettings({ known, onClose }: { known: Known; onClose: () => void }) {
  const t = useT();
  const groups = useMenuGroups(known);
  const shown = useStore(useContext(ViewStoreContext), (state) => state.shown);
  const setActiveTab = useShell((state) => state.setActiveTab);
  // Sans agent installé, personne ne peut répondre : la recherche dit seulement qu’elle n’a rien trouvé.
  const canAsk = (useInstalledProviders()?.length ?? 0) > 0;
  const place = placeOf(shown?.address, known);
  const page = useSubPage(place, known.modules);
  if (!shown) return null;
  return (
    <SettingsPage
      groups={withView(groups, place, shown.view, page)}
      selectedId={place.rubric}
      onSelectionChange={(id) => setActiveTab(SETTINGS_SECTION, id)}
      onBack={onClose}
      backLabel={t.rubrics.back}
      searchFallback={
        canAsk
          ? { label: t.rubrics.ask, icon: listIcon(MessageCircle), onPress: (text) => void askAlfred(text) }
          : undefined
      }
    />
  );
}

/** Ce que cette ouverture sait montrer. Un crochet : le même objet tant que rien ne change. */
function useKnown(tabs: BuiltInTab[], modules: ModuleSummary[], pages: ResolvedPage[]): Known {
  const creator = useShell(isCreator);
  // « Premiers pas » finis disparaissent à la prochaine ouverture, jamais sous les yeux.
  const [finished] = useState(() => useStartProgress.getState().finished);
  return { tabs: shownRubrics(tabs, { creator, finished }), modules, pages };
}

/** La vue demandée. Un crochet, pour la même raison : la source ne se redessine que si la vue change. */
function useAskedPlace(known: Known): Place {
  const active = useShell((state) => state.activeTab[SETTINGS_SECTION]);
  return placeOf(active, known);
}

/** La source de la vue demandée, et la fenêtre qui montre la vue remise. */
export function SettingsModal({
  tabs,
  modules = NO_MODULES,
  pages,
  onClose,
}: {
  tabs: BuiltInTab[];
  /** Modules installés : chacun a sa page dans « Modules ». */
  modules?: ModuleSummary[];
  /** Pages placées dans les Réglages par les modules. */
  pages: ResolvedPage[];
  onClose: () => void;
}) {
  const t = useT();
  const known = useKnown(tabs, modules, pages);
  const { address, load, item } = useAskedPlace(known);
  // La source ne dessine rien : elle remet ses sections au gabarit. La fenêtre se monte avec la première vue remise,
  // avant le dessin : un seul rendu, et le focus va dans la recherche.
  const [store] = useState(newViewStore);
  const isReady = useStore(store, (state) => state.shown !== undefined);
  const view = useLoadedViews((state) => (load ? state.views.get(load) : undefined));
  // biome-ignore lint/correctness/useExhaustiveDependencies: une fois par ouverture ; les chargeurs ne changent pas.
  useEffect(() => void loadOtherViews(tabs), []);
  return (
    <ViewStoreContext.Provider value={store}>
      {/* Remontée (`key`) à chaque changement de vue, crochets compris. */}
      <ViewBoundary key={address} address={address}>
        {typeof view === "function" ? (
          // Composant gardé par crochet (`describedSource`) : le même à chaque affichage de la vue.
          createElement(describedSource(view), { address, item })
        ) : (
          <WaitingSource address={address} load={load} failed={view === "failed"} />
        )}
      </ViewBoundary>
      {isReady ? (
        <Modal
          isOpen
          size="window"
          title={t.settings.title}
          onOpenChange={(open) => {
            if (!open) onClose();
          }}
        >
          <ShownSettings known={known} onClose={onClose} />
        </Modal>
      ) : null}
    </ViewStoreContext.Provider>
  );
}

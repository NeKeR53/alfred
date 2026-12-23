/**
 * Réglages d’Alfred : `SettingsPage` de Socle dans un `Dialog` `xl` (D-015). Les rubriques intégrées viennent de
 * `settingsTabs` ; puis le groupe « Modules », une entrée par module installé (`module:<id>`) avec tous ses réglages ;
 * puis les pages de l’espace de travail placées dans les Réglages, dans leur propre groupe, qui s’affichent dans le
 * contenu libre de leur rubrique.
 *
 * Une rubrique décrit ses sections par un crochet (`useSections`, ou `useRubric` avec son état) : seul celui de la
 * rubrique ouverte tourne, dans une source sans rendu, remontée à chaque changement de rubrique. Le gabarit, lui,
 * reste monté (socle-ui, D-702) : le menu garde sa position et sa recherche. La source remet ses sections avant le
 * dessin : le gabarit passe d’une rubrique à l’autre en un rendu, titre et sections ensemble. Les autres rubriques
 * gardent leur libellé et leurs mots-clés pour la recherche de la navigation. Chaque rubrique a son en-tête
 * (socle-ui 3.11, D-675) : tuile teintée, titre, intro, état.
 */
import { Boxes, FileText } from "lucide-react";
import { createContext, createElement, Fragment, type ReactNode, useContext, useLayoutEffect, useState } from "react";
import {
  EmptyState,
  Modal,
  type SettingsCategory,
  type SettingsGroup,
  SettingsPage,
  type SettingsSection,
  Stack,
} from "socle-ui";
import { createStore, type StoreApi, useStore } from "zustand";
import { useVersionSections } from "../features/modules/page/ModuleCreation";
import { MODULE_SETTINGS_PREFIX, useModulePageSections } from "../features/modules/page/ModuleSettings";
import { messages, useT } from "../i18n";
import type { ModuleSummary, ResolvedPage } from "../lib/types";
import { NamedIcon } from "./icons";
import { SETTINGS_SECTION } from "./navigationLayout";
import { PageFrame } from "./PageFrame";
import { useShell } from "./store";
import type { BuiltInTab, RubricView } from "./types";

const SPACE_PAGES = "pages";
const MODULES = "modules";
const NO_MODULES: ModuleSummary[] = [];

/** Une rubrique sans `useSections` : son rendu libre, en une seule section sans titre. */
const fallbackSections = (id: string, content: ReactNode): SettingsSection[] => [{ id, content }];

function spacePageContent(page: ResolvedPage) {
  return page.agent ? (
    <EmptyState title={messages().shell.pageToFix} description={messages().shell.agentPageInSettings} />
  ) : page.missing ? (
    <EmptyState title={messages().shell.pageInProgress} description={messages().shell.pageNotWrittenShort} />
  ) : (
    // Rubrique pleine (D-644) : la page prend toute la place de la rubrique, avec sa marge (D-671).
    <Stack fill padding={16}>
      <PageFrame key={page.reference} page={page} kind="page" />
    </Stack>
  );
}

/**
 * Description de la page, dans le « ? » de son titre : pas de phrase sous un titre (D-810, AP-105). Le « ? » d’une
 * section qui porte le nom de sa rubrique suit le titre de celle-ci.
 */
const pageHint = ({ title, description }: ResolvedPage): SettingsSection[] =>
  description ? [{ id: "page", title, hint: description }] : [];

/** Groupes de la navigation : chaque rubrique sans ses sections ; celles de la rubrique ouverte sont ajoutées. */
function buildGroups(
  tabs: BuiltInTab[],
  modules: ModuleSummary[],
  pages: ResolvedPage[],
  titles: { modules: string; spacePages: string; moduleKeywords: string[] },
): SettingsGroup[] {
  const groups: SettingsGroup[] = [];
  for (const tab of tabs) {
    const category: SettingsCategory = {
      id: tab.id,
      label: tab.label,
      icon: tab.icon ?? <FileText size={16} aria-hidden="true" />,
      keywords: tab.keywords,
      ...(tab.count !== undefined ? { count: tab.count } : {}),
      ...(tab.hue ? { hue: tab.hue } : {}),
      sections: [],
    };
    const name = tab.group ?? "";
    const last = groups[groups.length - 1];
    if (last && last.id === name) last.categories.push(category);
    else groups.push({ id: name, title: tab.groupTitle, categories: [category] });
  }
  if (modules.length) {
    // Le groupe « Modules » ne tient que les pages des modules ; une rubrique intégrée peut l’ouvrir avant elles.
    const opened = groups.find((group) => group.id === MODULES);
    const group: SettingsGroup = opened ?? { id: MODULES, title: titles.modules, categories: [] };
    if (!opened) groups.push(group);
    group.categories.push(
      ...[...modules]
        .sort((a, b) => a.name.localeCompare(b.name))
        .map((module) => ({
          id: `${MODULE_SETTINGS_PREFIX}${module.id}`,
          label: module.name || module.id,
          icon: <Boxes size={16} aria-hidden="true" />,
          hue: "steel" as const,
          keywords: [module.id, ...titles.moduleKeywords],
          sections: [],
        })),
    );
  }
  if (pages.length) {
    groups.push({
      id: SPACE_PAGES,
      title: titles.spacePages,
      categories: pages.map((page) => ({
        id: page.reference,
        label: page.title,
        icon: page.icon ? <NamedIcon name={page.icon} size={16} /> : <FileText size={16} aria-hidden="true" />,
        hue: "steel" as const,
        sections: [],
      })),
    });
  }
  return groups;
}

/** Ce que montre la rubrique ouverte : ses sections et son état, ou un contenu plein. */
type OpenView = RubricView & { content?: ReactNode };
type ShownRubric = { id: string; view: OpenView };

/** Rubrique remise par la source, lue par le gabarit : un magasin par fenêtre, pour ne redessiner que le gabarit. */
type RubricStore = StoreApi<{ shown?: ShownRubric }>;
const newRubricStore = (): RubricStore => createStore(() => ({}));
const RubricStoreContext = createContext(newRubricStore());

/** Remet au gabarit ce que montre la rubrique, avant le dessin : jamais un titre avec les sections d’une autre. */
function usePublishedRubric(id: string, { sections, content, status, progress }: OpenView) {
  const store = useContext(RubricStoreContext);
  useLayoutEffect(
    () => store.setState({ shown: { id, view: { sections, content, status, progress } } }),
    [store, id, sections, content, status, progress],
  );
  return null;
}

/** Groupes avec les sections de la rubrique montrée. */
const withRubric = (groups: SettingsGroup[], { id, view }: ShownRubric): SettingsGroup[] =>
  groups.map((group) => ({
    ...group,
    categories: group.categories.map((category) =>
      category.id === id
        ? {
            ...category,
            // Une section n’est jamais la même d’une rubrique à l’autre : son identifiant porte celui de la rubrique.
            sections: view.sections.map((section) => ({ ...section, id: `${id}/${section.id}` })),
            ...(view.content === undefined ? {} : { content: <Fragment key={id}>{view.content}</Fragment> }),
            ...(view.status ? { status: view.status } : {}),
            ...(view.progress ? { progress: view.progress } : {}),
          }
        : category,
    ),
  }));

/** Groupes du menu, sans sections : gardés tant que les rubriques, les modules et les pages ne changent pas. */
function useSettingsGroups(tabs: BuiltInTab[], modules: ModuleSummary[], pages: ResolvedPage[]) {
  const t = useT();
  const visiblePages = pages.filter((page) => !page.hidden);
  return buildGroups(tabs, modules, visiblePages, {
    modules: t.modules.settings.groupTitle,
    spacePages: t.shell.spacePages,
    moduleKeywords: t.modules.settings.aiKeywords,
  });
}

type PageProps = { tabs: BuiltInTab[]; modules: ModuleSummary[]; pages: ResolvedPage[] };

/**
 * Gabarit des Réglages, monté une seule fois : il suit la rubrique remise par la source, pas la rubrique demandée. Un
 * clic dans le menu le rend donc une fois, avec le titre et les sections de la nouvelle rubrique.
 */
function ShownSettings({ tabs, modules, pages }: PageProps) {
  const shown = useStore(useContext(RubricStoreContext), (state) => state.shown);
  const setActiveTab = useShell((state) => state.setActiveTab);
  const groups = useSettingsGroups(tabs, modules, pages);
  if (!shown) return null;
  return (
    <SettingsPage
      groups={withRubric(groups, shown)}
      selectedId={shown.id}
      onSelectionChange={(id) => setActiveTab(SETTINGS_SECTION, id)}
    />
  );
}

/**
 * Page d’un module : ses sections, tous ses réglages ; pour un module installé depuis un marketplace, sa version et sa
 * politique de mise à jour en dernier (Réglages > Extensions > Modules y mène).
 */
function ModuleSource({ id, module }: { id: string; module: string }) {
  const t = useT();
  const sections = useModulePageSections(module);
  const version = useVersionSections(module)
    .filter((section) => section.id === "version")
    .map((section) => ({ ...section, title: section.title ?? t.modules.dialogs.version }));
  return usePublishedRubric(id, { sections: [...sections, ...version] });
}
type UseSections = NonNullable<BuiltInTab["useSections"]> | NonNullable<BuiltInTab["useRubric"]>;

/**
 * Rubrique décrite par son crochet `useSections` : un composant par crochet, créé une fois et gardé, pour que le
 * crochet appelé soit toujours le même (règle des hooks, React Compiler).
 */
const describedSources = new WeakMap<UseSections, (props: { id: string }) => ReactNode>();
function describedSource(useSections: UseSections) {
  let Source = describedSources.get(useSections);
  if (!Source) {
    // biome-ignore lint/correctness/noComponentHookFactories: un composant par crochet de rubrique, créé une seule fois.
    Source = function DescribedSource({ id }: { id: string }) {
      const described = useSections();
      const view: RubricView = Array.isArray(described) ? { sections: described } : described;
      return usePublishedRubric(id, view);
    };
    describedSources.set(useSections, Source);
  }
  return Source;
}

/** Rubrique sans crochet : un contenu plein (sa liste, une page de l’espace) ou un rendu libre. */
function PlainSource({ id, tab, page }: { id: string; tab: BuiltInTab | undefined; page: ResolvedPage | undefined }) {
  const view: OpenView = tab?.content
    ? { sections: [], content: tab.content() }
    : page
      ? { sections: pageHint(page), content: spacePageContent(page) }
      : { sections: tab ? fallbackSections(tab.id, tab.render?.()) : [] };
  return usePublishedRubric(id, view);
}

/** Source de la rubrique ouverte : remontée (`key`) à chaque changement de rubrique, crochets compris. */
function rubricSource(id: string, tab: BuiltInTab | undefined, page: ResolvedPage | undefined): ReactNode {
  if (id.startsWith(MODULE_SETTINGS_PREFIX))
    return <ModuleSource key={id} id={id} module={id.slice(MODULE_SETTINGS_PREFIX.length)} />;
  const hook = tab?.content ? undefined : (tab?.useRubric ?? tab?.useSections);
  // Composant gardé par crochet (`describedSource`) : le même à chaque affichage de la rubrique.
  if (hook) return createElement(describedSource(hook), { key: id, id });
  return <PlainSource key={id} id={id} tab={tab} page={page} />;
}

export function SettingsModal({
  tabs,
  modules = NO_MODULES,
  pages,
  onClose,
}: {
  tabs: BuiltInTab[];
  /** Modules installés : chacun a sa page dans le groupe « Modules ». */
  modules?: ModuleSummary[];
  /** Pages de l’espace de travail placées dans les Réglages. */
  pages: ResolvedPage[];
  onClose: () => void;
}) {
  const t = useT();
  const active = useShell((state) => state.activeTab[SETTINGS_SECTION]);
  // La source ne dessine rien : elle remet ses sections au gabarit. La fenêtre se monte avec la première rubrique
  // remise, avant le dessin : un seul rendu, et le focus va dans la recherche.
  const [store] = useState(newRubricStore);
  const isReady = useStore(store, (state) => state.shown !== undefined);
  // Les crochets d’abord : une valeur calculée avant un crochet n’est pas gardée par le compilateur.
  // Une page masquée garde sa place dans l’espace, pas dans les Réglages.
  const isShown = (id: string) =>
    tabs.some((tab) => tab.id === id) ||
    modules.some((module) => `${MODULE_SETTINGS_PREFIX}${module.id}` === id) ||
    pages.some((page) => page.reference === id && !page.hidden);
  const first = modules[0]
    ? `${MODULE_SETTINGS_PREFIX}${modules[0].id}`
    : pages.find((page) => !page.hidden)?.reference;
  const selectedId = active && isShown(active) ? active : (tabs[0]?.id ?? first ?? "");
  const tab = tabs.find((candidate) => candidate.id === selectedId);
  const page = pages.find((candidate) => candidate.reference === selectedId);

  return (
    <RubricStoreContext.Provider value={store}>
      {rubricSource(selectedId, tab, page)}
      {isReady ? (
        <Modal
          isOpen
          size="xl"
          title={t.settings.title}
          onOpenChange={(open) => {
            if (!open) onClose();
          }}
        >
          <ShownSettings tabs={tabs} modules={modules} pages={pages} />
        </Modal>
      ) : null}
    </RubricStoreContext.Provider>
  );
}

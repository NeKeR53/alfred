/**
 * Réglages d’Alfred : `SettingsPage` de Socle dans un `Dialog` `xl` (D-015). Les rubriques intégrées viennent de
 * `settingsTabs` ; puis le groupe « Modules », une entrée par module installé (`module:<id>`) avec tous ses réglages ;
 * puis les pages de l’espace de travail placées dans les Réglages, dans leur propre groupe, qui s’affichent dans le
 * contenu libre de leur rubrique.
 *
 * Une rubrique décrit ses sections par un crochet (`useSections`) : seul celui de la rubrique ouverte tourne, dans
 * un hôte remonté à chaque changement de rubrique. Les autres rubriques gardent leur libellé et leurs mots-clés pour
 * la recherche de la navigation.
 */
import { Boxes, FileText } from "lucide-react";
import { type ReactNode, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  EmptyState,
  Modal,
  type SettingsCategory,
  type SettingsGroup,
  SettingsPage,
  type SettingsSection,
  Stack,
} from "socle-ui";
import { useVersionSections } from "../features/modules/page/ModuleCreation";
import { MODULE_SETTINGS_PREFIX, useModulePageSections } from "../features/modules/page/ModuleSettings";
import { messages, useT } from "../i18n";
import type { ModuleSummary, ResolvedPage } from "../lib/types";
import { SETTINGS_SECTION } from "./navigationLayout";
import { PageFrame } from "./PageFrame";
import { useShell } from "./store";
import type { BuiltInTab } from "./types";

const SPACE_PAGES = "pages";
const MODULES = "modules";
const NO_MODULES: ModuleSummary[] = [];

/** Une rubrique sans `useSections` : son rendu libre, en une seule section sans titre. */
const fallbackSections = (id: string, content: ReactNode): SettingsSection[] => [{ id, content }];

/** Premier ancêtre qui défile : la zone de contenu de `SettingsPage` (D-207). */
function scrollParent(element: HTMLElement): HTMLElement | null {
  for (let parent = element.parentElement; parent; parent = parent.parentElement) {
    const { overflowY } = getComputedStyle(parent);
    if (overflowY === "auto" || overflowY === "scroll") return parent;
  }
  return null;
}

/**
 * Le contenu libre d’une section de `SettingsPage` n’a pas de hauteur propre : un cadre de page y prendrait la
 * hauteur par défaut d’un `iframe` (150 px). Ce conteneur prend toute la hauteur restante de la zone de contenu, sous
 * le titre de la rubrique ; la page y défile seule, comme dans la zone principale.
 */
function FillRemaining({ children }: { children: ReactNode }) {
  const box = useRef<HTMLElement>(null);
  const [height, setHeight] = useState<number>();
  useLayoutEffect(() => {
    const element = box.current;
    const scroller = element ? scrollParent(element) : null;
    if (!element || !scroller) return;
    const measure = () => {
      const bottom = Number.parseFloat(getComputedStyle(scroller).paddingBottom) || 0;
      const top = element.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop;
      setHeight(Math.max(240, Math.floor(scroller.clientHeight - top - bottom)));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    return () => observer.disconnect();
  }, []);
  return (
    <Stack rootRef={box} {...(height === undefined ? {} : { height })}>
      {children}
    </Stack>
  );
}

function spacePageContent(page: ResolvedPage) {
  return page.agent ? (
    <EmptyState title={messages().shell.pageToFix} description={messages().shell.agentPageInSettings} />
  ) : page.missing ? (
    <EmptyState title={messages().shell.pageInProgress} description={messages().shell.pageNotWrittenShort} />
  ) : (
    <FillRemaining>
      <PageFrame key={page.reference} page={page} kind="page" />
    </FillRemaining>
  );
}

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
        icon: <FileText size={16} aria-hidden="true" />,
        sections: [],
      })),
    });
  }
  return groups;
}

type HostProps = {
  groups: SettingsGroup[];
  selectedId: string;
  tab: BuiltInTab | undefined;
  page: ResolvedPage | undefined;
  onSelect: (id: string) => void;
};

/** Gabarit des Réglages, avec les sections de la rubrique ouverte. */
function SettingsSections({
  groups,
  selectedId,
  sections,
  content,
  onSelect,
}: Omit<HostProps, "tab" | "page"> & { sections: SettingsSection[]; content?: ReactNode }) {
  const filled = groups.map((group) => ({
    ...group,
    categories: group.categories.map((category) =>
      category.id === selectedId ? { ...category, sections, ...(content === undefined ? {} : { content }) } : category,
    ),
  }));
  return <SettingsPage groups={filled} selectedId={selectedId} onSelectionChange={onSelect} />;
}

type DescribedProps = Omit<HostProps, "tab" | "page">;

/**
 * Page d’un module : ses sections, tous ses réglages ; pour un module installé depuis un marketplace, sa version et sa
 * politique de mise à jour en dernier (Réglages > Extensions > Modules y mène).
 */
function ModuleSettingsHost({ module, ...props }: DescribedProps & { module: string }) {
  const t = useT();
  const sections = useModulePageSections(module);
  const version = useVersionSections(module)
    .filter((section) => section.id === "version")
    .map((section) => ({ ...section, title: section.title ?? t.modules.dialogs.version }));
  return <SettingsSections {...props} sections={[...sections, ...version]} />;
}
type UseSections = NonNullable<BuiltInTab["useSections"]>;

/**
 * Rubrique décrite par son crochet `useSections` : un composant par crochet, créé une fois et gardé, pour que le
 * crochet appelé soit toujours le même (règle des hooks, React Compiler).
 */
const describedHosts = new WeakMap<UseSections, (props: DescribedProps) => ReactNode>();
function describedHost(useSections: UseSections) {
  let Host = describedHosts.get(useSections);
  if (!Host) {
    // biome-ignore lint/correctness/noComponentHookFactories: un composant par crochet de rubrique, créé une seule fois.
    Host = function DescribedSettings(props: DescribedProps) {
      const sections = useSections();
      return <SettingsSections {...props} sections={sections} />;
    };
    describedHosts.set(useSections, Host);
  }
  return Host;
}

/** Hôte de la rubrique ouverte : une rubrique décrite appelle son crochet, les autres donnent leur rendu libre. */
function SettingsHost({ tab, page, ...props }: HostProps) {
  if (props.selectedId.startsWith(MODULE_SETTINGS_PREFIX))
    return <ModuleSettingsHost {...props} module={props.selectedId.slice(MODULE_SETTINGS_PREFIX.length)} />;
  if (tab?.content) return <SettingsSections {...props} sections={[]} content={tab.content()} />;
  if (tab?.useSections) {
    const Described = describedHost(tab.useSections);
    return <Described {...props} />;
  }
  const sections: SettingsSection[] = tab
    ? fallbackSections(tab.id, tab.render?.())
    : page
      ? fallbackSections(page.reference, spacePageContent(page))
      : [];
  return <SettingsSections {...props} sections={sections} />;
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
  const setActiveTab = useShell((state) => state.setActiveTab);
  const visiblePages = useMemo(() => pages.filter((page) => !page.hidden), [pages]);
  const modulesTitle = t.modules.settings.groupTitle;
  const moduleKeywords = t.modules.settings.aiKeywords;
  const groups = useMemo(
    () =>
      buildGroups(tabs, modules, visiblePages, {
        modules: modulesTitle,
        spacePages: t.shell.spacePages,
        moduleKeywords,
      }),
    [tabs, modules, visiblePages, modulesTitle, t.shell.spacePages, moduleKeywords],
  );
  const ids = groups.flatMap((group) => group.categories.map((category) => category.id));
  const selectedId = active && ids.includes(active) ? active : (ids[0] ?? "");
  const tab = tabs.find((candidate) => candidate.id === selectedId);
  const page = visiblePages.find((candidate) => candidate.reference === selectedId);

  return (
    <Modal
      isOpen
      size="xl"
      title={t.settings.title}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <SettingsHost
        key={selectedId}
        groups={groups}
        selectedId={selectedId}
        tab={tab}
        page={page}
        onSelect={(id) => setActiveTab(SETTINGS_SECTION, id)}
      />
    </Modal>
  );
}

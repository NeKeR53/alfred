/**
 * Réglages d’Alfred : `SettingsPage` de Socle dans un `Dialog` `xl` (D-015). Les rubriques intégrées viennent de
 * `settingsTabs` ; puis le groupe « Modules », une entrée par module installé (`module:<id>`) avec tous ses réglages ;
 * puis les pages de l’espace de travail placées dans les Réglages, dans leur propre groupe, qui s’affichent dans le
 * contenu libre de leur rubrique.
 *
 * Une rubrique décrit ses sections par un crochet (`useSections`, ou `useRubric` avec son état) : seul celui de la
 * rubrique ouverte tourne, dans un hôte remonté à chaque changement de rubrique. Les autres rubriques gardent leur
 * libellé et leurs mots-clés pour la recherche de la navigation. Chaque rubrique a son en-tête (socle-ui 3.11,
 * D-675) : tuile teintée, titre, intro, état.
 */
import { Boxes, FileText } from "lucide-react";
import { createElement, type ReactNode } from "react";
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
      ...(tab.intro ? { intro: tab.intro } : {}),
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

/** Gabarit des Réglages, avec les sections de la rubrique ouverte, son état et sa progression. */
function SettingsSections({
  groups,
  selectedId,
  sections,
  content,
  status,
  progress,
  onSelect,
}: Omit<HostProps, "tab" | "page"> & {
  sections: SettingsSection[];
  content?: ReactNode;
  status?: RubricView["status"];
  progress?: RubricView["progress"];
}) {
  const filled = groups.map((group) => ({
    ...group,
    categories: group.categories.map((category) =>
      category.id === selectedId
        ? {
            ...category,
            sections,
            ...(content === undefined ? {} : { content }),
            ...(status ? { status } : {}),
            ...(progress ? { progress } : {}),
          }
        : category,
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
type UseSections = NonNullable<BuiltInTab["useSections"]> | NonNullable<BuiltInTab["useRubric"]>;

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
      const described = useSections();
      const view: RubricView = Array.isArray(described) ? { sections: described } : described;
      return <SettingsSections {...props} {...view} />;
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
  // Composant gardé par crochet (`describedHost`) : le même à chaque affichage de la rubrique.
  const hook = tab?.useRubric ?? tab?.useSections;
  if (hook) return createElement(describedHost(hook), props);
  if (page) return <SettingsSections {...props} sections={[]} content={spacePageContent(page)} />;
  const sections: SettingsSection[] = tab ? fallbackSections(tab.id, tab.render?.()) : [];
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
  const visiblePages = pages.filter((page) => !page.hidden);
  const modulesTitle = t.modules.settings.groupTitle;
  const moduleKeywords = t.modules.settings.aiKeywords;
  const groups = buildGroups(tabs, modules, visiblePages, {
    modules: modulesTitle,
    spacePages: t.shell.spacePages,
    moduleKeywords,
  });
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

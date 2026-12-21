/**
 * « Ordre du menu » : toutes les sections et pages, masquées comprises, avec de quoi les réafficher, les renommer et
 * les réordonner. Décrit par données pour `SettingsPage` de Socle : une ligne par section, puis les onglets de chaque
 * section qui en a plusieurs, puis les pages placées dans les Réglages.
 */
import { ArrowDown, ArrowUp, Eye, EyeOff, History, Pencil, SquareArrowOutUpRight } from "lucide-react";
import { useState } from "react";
import { type Action, type ItemSetting, type SettingsSection, type SettingTag, useOpenForm } from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import type { ModuleSummary, ResolvedPage, Snapshot } from "../../lib/types";
import { applyLayoutChange } from "../../shell/navigationEditing";
import {
  isModuleHidden,
  pagesOf,
  renamePage,
  renameSection,
  reorderSections,
  reorderTabs,
  SETTINGS_SECTION,
  setPageHidden,
  setSectionHidden,
  shift,
} from "../../shell/navigationLayout";
import { useShell } from "../../shell/store";
import { openModules } from "../modules/page/open";
import { PageHistoryDialog } from "./PageHistory";

const icon = (Icon: typeof Eye) => <Icon size={16} aria-hidden="true" />;

/**
 * Module désactivé qui emporte cette ligne. Activer un module se fait seulement dans sa fiche (page Modules) : la
 * ligne le dit et mène à la fiche, elle ne le réactive pas.
 */
function hiddenModuleOf(snapshot: Snapshot, module: string): ModuleSummary | undefined {
  return isModuleHidden(snapshot, module) ? snapshot.modules.find((candidate) => candidate.id === module) : undefined;
}

const moduleName = (module: ModuleSummary) => module.name || module.id;

/**
 * État d’une ligne, dans la colonne d’état (`statusColumn`) : masquée (par elle-même ou par son module), en lecture
 * seule, sinon son nombre d’onglets. Un seul, sur la ligne du nom : masquer une page ne change pas la hauteur de la
 * ligne et ne décale rien.
 */
function tagsOf(
  t: AlfredMessages,
  owner: ModuleSummary | undefined,
  hidden: boolean,
  readOnly: boolean | undefined,
  tabs?: string,
): SettingTag[] {
  const tags: SettingTag[] = [
    ...(owner
      ? [{ label: t.navigationSettings.moduleDisabled(moduleName(owner)), tone: "neutral" as const }]
      : hidden
        ? [{ label: t.navigationSettings.hidden, tone: "neutral" as const }]
        : []),
    ...(readOnly ? [{ label: t.navigationSettings.readOnly, tone: "neutral" as const }] : []),
    ...(tabs ? [{ label: tabs, tone: "neutral" as const }] : []),
  ];
  return tags.slice(0, 1);
}

/** Actions d’une ligne : l’affichage d’abord (l’icône visible), puis monter, descendre, renommer, l’historique. */
function rowActions({
  t,
  subject,
  hidden,
  first,
  last,
  owner,
  onMove,
  onRename,
  onToggle,
  onHistory,
}: {
  t: AlfredMessages;
  subject: string;
  hidden: boolean;
  first: boolean;
  last: boolean;
  owner: ModuleSummary | undefined;
  onMove: (offset: -1 | 1) => void;
  onRename: () => void;
  onToggle: () => void;
  onHistory?: () => void;
}): Action[] {
  return [
    owner
      ? {
          id: "module",
          label: t.navigationSettings.openModule(moduleName(owner)),
          icon: icon(SquareArrowOutUpRight),
          onPress: () => openModules({ module: owner.id }),
        }
      : {
          id: "toggle",
          label: hidden ? t.navigationSettings.show(subject) : t.navigationSettings.hide(subject),
          icon: icon(hidden ? Eye : EyeOff),
          onPress: onToggle,
        },
    {
      id: "up",
      label: t.navigationSettings.moveUp(subject),
      icon: icon(ArrowUp),
      isDisabled: first,
      onPress: () => onMove(-1),
    },
    {
      id: "down",
      label: t.navigationSettings.moveDown(subject),
      icon: icon(ArrowDown),
      isDisabled: last,
      onPress: () => onMove(1),
    },
    { id: "rename", label: t.navigationSettings.rename(subject), icon: icon(Pencil), onPress: onRename },
    ...(onHistory
      ? [{ id: "history", label: t.navigationSettings.history(subject), icon: icon(History), onPress: onHistory }]
      : []),
  ];
}

function pageRows(
  t: AlfredMessages,
  snapshot: Snapshot,
  place: string,
  pages: ResolvedPage[],
  rename: (page: ResolvedPage) => void,
  history: (page: ResolvedPage) => void,
): ItemSetting[] {
  return pages.map((page, index) => {
    const owner = hiddenModuleOf(snapshot, page.module);
    return {
      id: `page:${page.reference}`,
      type: "item",
      label: page.title,
      tags: tagsOf(t, owner, page.hidden, page.readOnly),
      actions: rowActions({
        t,
        subject: t.navigationSettings.pageSubject(page.title),
        hidden: page.hidden || Boolean(owner),
        first: index === 0,
        last: index === pages.length - 1,
        owner,
        onMove: (offset) =>
          void applyLayoutChange((current) => {
            const order = shift(
              pagesOf(current, place).map((candidate) => candidate.reference),
              page.reference,
              offset,
            );
            return order ? reorderTabs(current, place, order, page.reference) : null;
          }),
        onRename: () => rename(page),
        onHistory: () => history(page),
        onToggle: () => void applyLayoutChange((current) => setPageHidden(current, page.reference, !page.hidden)),
      }),
    };
  });
}

export function useNavigationSections(): SettingsSection[] {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const openForm = useOpenForm();
  const [history, setHistory] = useState<ResolvedPage>();
  if (!snapshot) return [];
  const { sections, settingsPages } = snapshot;

  const rename = (kind: "section" | "page", id: string, label: string) =>
    void openForm({
      title:
        kind === "section"
          ? t.navigationSettings.renameSectionTitle(label)
          : t.navigationSettings.renamePageTitle(label),
      submitLabel: t.navigationSettings.renameSubmit,
      initialValues: { name: label },
      fields: [{ name: "name", label: t.navigationSettings.name, isRequired: true, autoComplete: "off" }],
    }).then((values) => {
      const name = String(values?.name ?? "").trim();
      if (!values || !name || name === label) return;
      void applyLayoutChange((current) =>
        kind === "section" ? renameSection(current, id, name) : renamePage(current, id, name),
      );
    });
  const renamePageOf = (page: ResolvedPage) => rename("page", page.reference, page.title);

  const sectionRows: ItemSetting[] = sections.map((section, index) => {
    const owner = hiddenModuleOf(snapshot, section.module);
    // Une section d’une seule page tient sur une ligne : la section et sa page s’affichent ensemble.
    const only = section.pages.length === 1 ? section.pages[0] : undefined;
    const hidden = section.hidden || Boolean(only?.hidden);
    return {
      id: `section:${section.id}`,
      type: "item",
      label: section.label,
      tags: tagsOf(
        t,
        owner,
        hidden,
        only?.readOnly,
        only ? undefined : t.navigationSettings.tabCount(section.pages.length),
      ),
      actions: rowActions({
        t,
        subject: t.navigationSettings.sectionSubject(section.label),
        hidden: hidden || Boolean(owner),
        first: index === 0,
        last: index === sections.length - 1,
        owner,
        onMove: (offset) =>
          void applyLayoutChange((current) => {
            const order = shift(
              current.sections.map((candidate) => candidate.id),
              section.id,
              offset,
            );
            return order ? reorderSections(current, order, section.id) : null;
          }),
        onRename: () => rename("section", section.id, section.label),
        onHistory: only ? () => setHistory(only) : undefined,
        onToggle: () => {
          void applyLayoutChange((current) => setSectionHidden(current, section.id, !hidden));
          // Réafficher la ligne réaffiche aussi la page seule, si elle avait été masquée à part.
          if (hidden && only?.hidden)
            void applyLayoutChange((current) => setPageHidden(current, only.reference, false));
        },
      }),
    };
  });

  return [
    {
      id: "sections",
      title: t.navigationSettings.sectionsTitle,
      description: t.navigationSettings.sectionsDescription,
      statusColumn: true,
      settings: sectionRows,
      emptyMessage: t.navigationSettings.sectionsEmpty,
      content: history ? <PageHistoryDialog page={history} onClose={() => setHistory(undefined)} /> : undefined,
    },
    ...sections
      .filter((section) => section.pages.length > 1)
      .map((section) => ({
        id: `tabs:${section.id}`,
        title: t.navigationSettings.tabsTitle(section.label),
        statusColumn: true,
        settings: pageRows(t, snapshot, section.id, section.pages, renamePageOf, setHistory),
      })),
    {
      id: "settings-pages",
      title: t.navigationSettings.settingsPagesTitle,
      description: t.navigationSettings.settingsPagesDescription,
      statusColumn: true,
      settings: pageRows(t, snapshot, SETTINGS_SECTION, settingsPages, renamePageOf, setHistory),
      emptyMessage: t.navigationSettings.settingsPagesEmpty,
    },
  ];
}

/**
 * Page d’un module, ouverte depuis « Modules » : les pages qu’il place dans les Réglages, tous ses réglages, puis sa
 * version et sa politique de mise à jour s’il vient d’un marketplace. Et chacune de ces pages, en pleine rubrique.
 */
import { ArrowRight, FileText } from "lucide-react";
import { EmptyState, type SettingsSection, Stack } from "socle-ui";
import { messages, useT } from "../../../i18n";
import type { ResolvedPage } from "../../../lib/types";
import { listIcon, NamedIcon } from "../../../shell/icons";
import { PageFrame } from "../../../shell/PageFrame";
import { useShell } from "../../../shell/store";
import type { RubricView } from "../../../shell/types";
import { useVersionSections } from "../../modules/page/ModuleCreation";
import { useModulePageSections } from "../../modules/page/ModuleSettings";
import { openSettings } from "../open";

const NO_PAGES: ResolvedPage[] = [];

export function useModulePage(module: string): SettingsSection[] {
  const t = useT();
  const pages = useShell((state) => state.snapshot?.settingsPages) ?? NO_PAGES;
  const sections = useModulePageSections(module);
  const version = useVersionSections(module)
    .filter((section) => section.id === "version")
    .map((section) => ({ ...section, title: section.title ?? t.modules.dialogs.version }));
  const own = pages.filter((page) => page.module === module && !page.hidden);
  const placed: SettingsSection = {
    id: "pages",
    title: t.rubrics.modulePages,
    settings: own.map((page) => ({
      id: page.reference,
      type: "item",
      label: page.title,
      description: page.description || undefined,
      icon: page.icon ? <NamedIcon name={page.icon} size={16} /> : listIcon(FileText),
      actions: [
        {
          id: "open",
          label: t.rubrics.openPage,
          icon: listIcon(ArrowRight),
          primary: true,
          onPress: () => openSettings(page.reference),
        },
      ],
    })),
  };
  return [...(own.length ? [placed] : []), ...sections, ...version];
}

function pageContent(page: ResolvedPage) {
  return page.agent ? (
    <EmptyState title={messages().shell.pageToFix} description={messages().shell.agentPageInSettings} />
  ) : page.missing ? (
    <EmptyState title={messages().shell.pageInProgress} description={messages().shell.pageNotWrittenShort} />
  ) : (
    // Rubrique pleine (D-644) : la page prend toute la place, avec sa marge (D-671).
    <Stack fill padding={16}>
      <PageFrame key={page.reference} page={page} kind="page" />
    </Stack>
  );
}

/** Une page qu’un module place dans les Réglages. */
export function useSettingsPage(reference: string): RubricView {
  const page = useShell((state) => state.snapshot?.settingsPages.find((one) => one.reference === reference));
  return { sections: [], content: page ? pageContent(page) : null };
}

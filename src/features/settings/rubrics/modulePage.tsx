/** Page d’un module dans les Réglages, et chacune des pages qu’il y place, en pleine rubrique. */
import { EmptyState, Stack } from "socle-ui";
import { messages } from "../../../i18n";
import type { ResolvedPage } from "../../../lib/types";
import { PageFrame } from "../../../shell/PageFrame";
import { useShell } from "../../../shell/store";
import type { RubricView } from "../../../shell/types";

export { useModulePage } from "../../modules/page/ModuleSettings";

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

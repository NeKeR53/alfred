/**
 * Panneau de droite de la page Agent quand l’agent a ouvert une vue de module (`alfred view open`) : le cadre de la
 * vue, un panneau isolé comme celui d’une page, dont l’hôte est la conversation. Ses données arrivent comme sélection.
 */
import { useLayoutEffect } from "react";
import { EmptyState } from "socle-ui";
import { useT } from "../../i18n";
import { publishSelection } from "../../shell/frameBridge";
import { PageFrame } from "../../shell/PageFrame";
import { useShell } from "../../shell/store";
import { viewHost } from "./conversationViews";
import type { ConversationView } from "./model";

export function ConversationViewPanel({ conversation, view }: { conversation: string; view: ConversationView }) {
  const t = useT();
  const page = useShell((state) =>
    state.snapshot?.conversationViews?.find((candidate) => candidate.reference === view.view),
  );
  // Avant que le cadre ne demande son contexte : il reçoit tout de suite les données enregistrées.
  useLayoutEffect(() => {
    publishSelection(viewHost(conversation), view.data ?? null);
  }, [conversation, view.data]);
  if (!page)
    return (
      <EmptyState
        title={t.agent.views.missing(view.title)}
        description={t.agent.views.missingDescription}
        size="compact"
      />
    );
  return (
    <PageFrame
      key={`${conversation}:${page.reference}`}
      page={page}
      kind="panel"
      host={viewHost(conversation)}
      conversation={conversation}
    />
  );
}

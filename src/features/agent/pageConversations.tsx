/** Conversations d’une page (page agent, ou emplacement d’une page) : lesquelles, et l’encart d’un harnais disparu. */
import type { ReactNode } from "react";
import { Alert } from "socle-ui";
import { useT } from "../../i18n";
import { PROVIDER_LABEL, useInstalledProviders } from "./harness";
import type { Conversation, ConversationHeader } from "./model";
import { agentModel } from "./pageModel";
import type { ModelChoice } from "./panel/agentPreferences";
import { useAgents } from "./store";

/** Conversations montrées à la fois dans la liste d’une page : au-delà, elle ralentit ; « Afficher plus » les ajoute. */
export const SHOWN_CONVERSATIONS = 100;

export const ownedBy = (header: ConversationHeader, reference: string) =>
  Boolean(header.origin?.agent) && header.origin?.reference === reference && !header.archived;

/** Conversations commencées de la page, la plus récemment utilisée d’abord. */
export function pageConversations(headers: readonly ConversationHeader[], reference: string): ConversationHeader[] {
  return headers
    .filter((header) => header.started && ownedBy(header, reference))
    .sort((left, right) => right.updatedAt - left.updatedAt);
}

/** Conversation commencée dont le harnais a disparu : elle garde son historique, l’utilisateur choisit de continuer. */
export function useHarnessAlert(conversation: Conversation | undefined, choice?: ModelChoice): ReactNode {
  const t = useT();
  const installed = useInstalledProviders();
  const defaults = useAgents((state) => state.defaults);
  const update = useAgents((state) => state.update);
  if (!conversation?.started || !installed?.length || installed.includes(conversation.provider)) return undefined;
  const replacement = choice && installed.includes(choice.provider) ? choice : agentModel(defaults);
  return (
    <Alert
      tone="warning"
      action={{
        label: t.agent.harness.continueWith(PROVIDER_LABEL[replacement.provider]),
        onPress: () =>
          update(conversation.id, {
            provider: replacement.provider,
            model: replacement.model,
            effort: replacement.effort,
          }),
      }}
    >
      {t.agent.harness.gone(PROVIDER_LABEL[conversation.provider])}
    </Alert>
  );
}

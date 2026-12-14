import { useRef } from "react";
import { useOpenForm } from "socle-ui";
import { useT } from "../../i18n";
import { type Conversation, MAX_TITLE_LENGTH } from "./model";
import { useAgents } from "./store";

/** Renomme une conversation dans un formulaire court, ouvert une seule fois à la fois. */
export function useRenameConversation(conversation: Conversation | undefined): () => Promise<void> {
  const t = useT();
  const openForm = useOpenForm();
  const renaming = useRef(false);
  return async () => {
    if (!conversation || renaming.current) return;
    renaming.current = true;
    const { id, title } = conversation;
    try {
      await openForm({
        title: t.agent.renameTitle(title),
        fields: [
          {
            name: "title",
            label: t.agent.conversationName,
            autoComplete: "off",
            isRequired: true,
            maxLength: MAX_TITLE_LENGTH,
          },
        ],
        initialValues: { title },
        submitLabel: t.common.rename,
        onSubmit: async (values) => {
          const next = String(values.title ?? "").trim();
          if (next && next !== title) await useAgents.getState().rename(id, next);
        },
      });
    } finally {
      renaming.current = false;
    }
  };
}

/**
 * Messages en attente : `MessageQueue` de Socle, posé sur la saisie, sous le plan (D-744). Une ligne par message, avec
 * ses pastilles de références ; envoyer maintenant, modifier sur place et retirer sont toujours visibles, et la ligne se
 * tire pour changer l’ordre. Seul ⌘/Ctrl+Entrée met un message ici ; un message en train de partir (Entrée) n’y passe
 * jamais : le relevé le montre, en pointillés.
 */
import { MessageQueue } from "socle-ui";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { useComposerLocked } from "./drafts";
import { mentionReferences } from "./lib/composerReferences";
import { isWatchMessage, type QueuedMessage } from "./model";
import { useAgents } from "./store";

/**
 * Aperçu d’un message en file, comme dans OneApp : son texte, « Texte collé » pour un collage seul, sinon le texte
 * envoyé avec des pièces jointes seules.
 */
export function queuedPreview(message: QueuedMessage["message"]): string {
  if (message.text.trim()) return message.text;
  if (message.contexts.length) return messages().agent.composer.pasted;
  return message.attachments.length ? messages().agent.attachmentsOnly : message.text;
}

/** Comme dans OneApp, un message avec pièces jointes ou texte collé ne se reprend pas dans la saisie. */
function queuedEditable(message: QueuedMessage["message"]): boolean {
  return !message.attachments.length && !message.contexts.length;
}

/**
 * Modifiable sur place, dans la file : le texte seul change, donc pas un message à pastilles (leurs positions ne
 * suivraient pas le texte), ni un message avec pièces jointes ou texte collé.
 */
function queuedTextEditable(message: QueuedMessage["message"]): boolean {
  return queuedEditable(message) && !message.references?.length;
}

/** Un message que la pile montre : ni en train de partir, ni un suivi (AP-181). */
export const isWaiting = (item: QueuedMessage) => !item.sending && !isWatchMessage(item.id);

export function QueueList({
  queue,
  disabled,
  onSendNow,
  onChangeText,
  onRemove,
  onReorder,
}: {
  queue: QueuedMessage[];
  disabled?: boolean;
  onSendNow: (item: QueuedMessage) => void;
  onChangeText: (item: QueuedMessage, text: string) => void;
  onRemove: (item: QueuedMessage) => void;
  onReorder: (ids: string[]) => Promise<void> | void;
}) {
  // Un message en train de partir n’est plus en attente : le relevé le montre. Un suivi ne se montre nulle part.
  const waiting = queue.filter(isWaiting);
  const byId = new Map(waiting.map((item) => [item.id, item]));
  const run = (action: (item: QueuedMessage) => void) => (id: string) => {
    const item = byId.get(id);
    if (item) action(item);
  };
  return (
    <MessageQueue
      items={waiting.map(({ id, message }) => ({
        id,
        text: queuedPreview(message),
        // Les pastilles se posent dans le texte du message, pas dans l’aperçu d’un message sans texte.
        references: message.text.trim() ? mentionReferences(message.references ?? []) : [],
        isEditable: queuedTextEditable(message),
      }))}
      onReorder={(ids) => {
        // Ce que la pile ne montre pas (message qui part, suivi) garde sa place dans la file du store.
        const next = [...ids];
        return onReorder(queue.map((item) => (isWaiting(item) ? (next.shift() ?? item.id) : item.id)));
      }}
      onChangeText={(id, text) => {
        const item = byId.get(id);
        if (item) onChangeText(item, text);
      }}
      onRemove={run(onRemove)}
      onSendNow={run(onSendNow)}
      isDisabled={disabled}
    />
  );
}

const NO_QUEUE: QueuedMessage[] = [];

/** File d’une conversation, reliée au store ; rien quand aucun message n’attend. */
export function ConversationQueue({ conversationId }: { conversationId: string }) {
  const queue = useAgents((state) => state.runtime[conversationId]?.queued) ?? NO_QUEUE;
  const unqueue = useAgents((state) => state.unqueue);
  const sendQueuedNow = useAgents((state) => state.sendQueuedNow);
  const reorderQueued = useAgents((state) => state.reorderQueued);
  const editQueued = useAgents((state) => state.editQueued);
  const agentsReady = useAgents((state) => state.ready);
  const locked = useComposerLocked(conversationId, agentsReady);
  const failed = (title: string, error: unknown) => notify({ title, description: errorMessage(error), tone: "error" });
  return (
    <QueueList
      queue={queue}
      disabled={locked}
      onChangeText={(item, text) => {
        try {
          editQueued(conversationId, item.id, text);
        } catch (error) {
          failed(messages().agent.composer.notEdited, error);
        }
      }}
      onRemove={(item) => unqueue(conversationId, item.id)}
      onSendNow={(item) =>
        void sendQueuedNow(conversationId, item.id).catch((error) => failed(messages().agent.transcript.notSent, error))
      }
      onReorder={(ids) => reorderQueued(conversationId, ids)}
    />
  );
}

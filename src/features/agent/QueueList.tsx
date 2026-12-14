/**
 * Messages en attente : `MessageQueue` `stack` de Socle, au-dessus de la saisie, dans le style du suivi du plan (D-443,
 * D-650). Au repos, une ligne : le prochain message à partir et « +N » ; au survol, la liste grandit vers le haut, une
 * ligne par message, avec ses pastilles de références. On glisse une ligne pour la déplacer, on clique son texte pour le
 * modifier sur place, ↑ l’envoie tout de suite, × la retire. Seul ⌘/Ctrl+Entrée met un message ici ; un message en
 * train de partir (Entrée) n’y passe jamais : le relevé le montre, en pointillés.
 */
import { MessageQueue } from "socle-ui";
import { messages } from "../../i18n";
import { mentionReferences } from "./lib/composerReferences";
import type { QueuedMessage } from "./model";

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
export function queuedEditable(message: QueuedMessage["message"]): boolean {
  return !message.attachments.length && !message.contexts.length;
}

/**
 * Modifiable sur place, dans la pile : le texte seul change, donc pas un message à pastilles (leurs positions ne
 * suivraient pas le texte), ni un message avec pièces jointes ou texte collé.
 */
export function queuedTextEditable(message: QueuedMessage["message"]): boolean {
  return queuedEditable(message) && !message.references?.length;
}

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
  // Un message en train de partir n’est plus en attente : le relevé le montre.
  const waiting = queue.filter((item) => !item.sending);
  const byId = new Map(waiting.map((item) => [item.id, item]));
  const run = (action: (item: QueuedMessage) => void) => (id: string) => {
    const item = byId.get(id);
    if (item) action(item);
  };
  return (
    <MessageQueue
      variant="stack"
      items={waiting.map(({ id, message }) => ({
        id,
        text: queuedPreview(message),
        // Les pastilles se posent dans le texte du message, pas dans l’aperçu d’un message sans texte.
        references: message.text.trim() ? mentionReferences(message.references ?? []) : [],
        isEditable: queuedTextEditable(message),
      }))}
      onReorder={(ids) => {
        // Les messages en train de partir gardent leur place en tête de la file du store.
        const leaving = queue.filter((item) => item.sending).map((item) => item.id);
        return onReorder([...leaving, ...ids]);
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

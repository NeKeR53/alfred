/** Enregistrement des conversations : sans écran, ce qu’il faut montrer passe par `saved` et `refused`. */
import { invoke } from "../../lib/native";
import { tables } from "./conversationTables";
import { type Conversation, compactForStorage, type QueuedMessage } from "./model";

const { saveTimers, failedSaves, movedTurns } = tables;

export function withoutMoved(conversation: Conversation): Conversation {
  const moved = movedTurns.get(conversation.id);
  if (!moved) return conversation;
  return { ...conversation, turns: conversation.turns.filter((turn) => !moved.has(turn.id)) };
}

export interface ConversationSaving {
  /** État le plus récent, annonces retenues comprises. */
  current: (id: string) => Conversation | undefined;
  queued: (id: string) => QueuedMessage[];
  /** Le chargement a échoué : rien ne s’écrit. */
  blocked: () => boolean;
  saved: () => void;
  refused: (id: string, error: unknown) => void;
}

export function createConversationSaving({ current, queued, blocked, saved, refused }: ConversationSaving) {
  /** Enregistre une conversation ; rien tant que le chargement a échoué, pour ne pas écrire par-dessus l’historique. */
  const save = async (id: string): Promise<boolean> => {
    clearTimeout(saveTimers.get(id));
    saveTimers.delete(id);
    if (blocked()) return false;
    // Lue avec ses annonces retenues, sans les publier : enregistrer ne change pas l’affichage.
    const conversation = current(id);
    if (!conversation) {
      failedSaves.delete(id);
      return true;
    }
    // Les échanges déjà rangés en archive, encore à l’écran, ne reviennent pas dans le fil enregistré.
    const kept = withoutMoved(conversation);
    const waiting = queued(id).map(({ id: queuedId, message: queuedMessage }) => ({
      id: queuedId,
      message: queuedMessage,
    }));
    try {
      await invoke("conversations.save", {
        conversation: { ...compactForStorage(kept), ...(waiting.length ? { queued: waiting } : {}) },
      });
      failedSaves.delete(id);
      saved();
      return true;
    } catch (error) {
      failedSaves.add(id);
      refused(id, error);
      return false;
    }
  };

  function scheduleSave(id: string) {
    if (saveTimers.has(id)) return;
    saveTimers.set(
      id,
      setTimeout(() => void save(id), 1500),
    );
  }

  return { save, scheduleSave };
}

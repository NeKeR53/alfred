/**
 * File des messages d’une conversation : ajout, modification, ordre et prochain départ. Les mots de l’utilisateur
 * (`immediate`) passent devant ; les envois d’une conversation se font un à la fois. La remise au harnais est à
 * l’appelant (`deliver`).
 */
import { messages } from "../../i18n";
import { isSpokenRequest } from "../voice/spokenRequest";
import { tables } from "./conversationTables";
import type { Conversation, ConversationRuntime, QueuedMessage, Turn } from "./model";

const { deliveries } = tables;

/** Place des mots de l’utilisateur dans la file : devant tout le reste, derrière les siens déjà en route. */
export function ahead(queued: QueuedMessage[], item: QueuedMessage) {
  const at = queued.filter((other) => other.immediate).length;
  return [...queued.slice(0, at), item, ...queued.slice(at)];
}

/** Des mots de l’utilisateur pas encore remis : ils partent avant la file. */
export const hasImmediate = (queued: readonly QueuedMessage[] | undefined) =>
  Boolean(queued?.some((item) => item.immediate));

/** Le prochain message de la file : le plus ancien qui n’est pas déjà en train de partir. */
export const nextWaiting = (queued: readonly QueuedMessage[] | undefined) => queued?.find((item) => !item.sending);

/** Après un arrêt ou une erreur, un message pas encore remis redevient un message ordinaire : visible, il attend. */
export const unsent = (queued: readonly QueuedMessage[]): QueuedMessage[] =>
  queued.map(({ id, message }) => ({ id, message }));

/**
 * Tours d’une conversation quand un message glissé dans la réponse devient le sien : le tour en cours finit, sa suite
 * passe sous le message. `answer` : la fin de la réponse qui passe sous lui.
 */
export function slideTurns(latest: Conversation, turn: Turn, answer: Turn["items"]): Turn[] {
  // La photo de début passe au nouveau tour : la fin de la réponse dira tout ce qui a changé depuis.
  const last = latest.turns.at(-1);
  const carried = last?.status === "running" ? { snapshot: last.snapshot, undoUnavailable: last.undoUnavailable } : {};
  // La suite répond aussi à la demande dictée qu’elle prolonge : elle se dit (AP-38). Une demande de la pastille
  // est dite par le cœur : la marque l’en ferait dire deux fois.
  const user =
    last?.status === "running" && last.user.spoken && !isSpokenRequest(turn.user)
      ? { ...turn.user, spoken: true }
      : turn.user;
  return [
    ...latest.turns.map((item, index) => {
      if (index !== latest.turns.length - 1) return item;
      const items = answer.length ? item.items.slice(0, -1) : item.items;
      return item.status === "running"
        ? {
            ...item,
            items,
            status: "done" as const,
            endedAt: Math.max(item.startedAt, Date.now()),
            snapshot: undefined,
            undoUnavailable: undefined,
          }
        : { ...item, items };
    }),
    { ...turn, user, ...carried },
  ];
}

interface MessageQueueDeps {
  queued: (id: string) => QueuedMessage[];
  patchRuntime: (id: string, change: (runtime: ConversationRuntime) => ConversationRuntime) => void;
  /** La file a changé : elle s’enregistre avec la conversation. */
  changed: (id: string) => void;
  /** Remet le message au harnais ; `false` : il attend l’occasion suivante. */
  deliver: (id: string, queuedId: string) => Promise<boolean>;
}

export function createMessageQueue({ queued, patchRuntime, changed, deliver }: MessageQueueDeps) {
  /** Change la file d’une conversation ; elle est enregistrée avec la conversation, comme dans OneApp. */
  const setQueue = (id: string, change: (queued: QueuedMessage[]) => QueuedMessage[]) => {
    patchRuntime(id, (runtime) => ({ ...runtime, queued: change(runtime.queued) }));
    changed(id);
  };

  /** Un envoi à la fois par conversation : les messages partent dans l’ordre où l’utilisateur les a envoyés. */
  const inTurn = (id: string, work: () => Promise<unknown>): Promise<void> => {
    const previous = deliveries.get(id) ?? Promise.resolve();
    const delivery = previous
      .catch(() => undefined)
      .then(work)
      .then(() => undefined);
    deliveries.set(id, delivery);
    const forget = () => {
      if (deliveries.get(id) === delivery) deliveries.delete(id);
    };
    void delivery.then(forget, forget);
    return delivery;
  };

  /** Remet les mots qui attendent, du plus ancien au plus récent, tant que le harnais les prend. */
  const pump = async (id: string) => {
    for (;;) {
      const item = queued(id).find((candidate) => candidate.immediate);
      if (!item || !(await deliver(id, item.id))) return;
    }
  };

  /** Une occasion de remettre un message qui attend : par événement, sans minuterie. */
  const poke = (id: string) => {
    if (!hasImmediate(queued(id))) return;
    void inTurn(id, () => pump(id)).catch((error: unknown) => console.warn("Message non remis :", error));
  };

  return {
    setQueue,
    inTurn,
    pump,
    poke,

    reorderQueued(id: string, queuedIds: readonly string[]) {
      const queue = queued(id);
      const byId = new Map(queue.map((item) => [item.id, item]));
      const ordered = queuedIds.flatMap((queuedId) => byId.get(queuedId) ?? []);
      if (ordered.length !== queue.length || new Set(ordered).size !== queue.length) return;
      setQueue(id, () => ordered);
    },

    moveQueued(id: string, queuedId: string, offset: -1 | 1) {
      const queue = [...queued(id)];
      const index = queue.findIndex((item) => item.id === queuedId);
      if (index < 0 || index + offset < 0 || index + offset >= queue.length) return;
      [queue[index], queue[index + offset]] = [queue[index + offset], queue[index]];
      setQueue(id, () => queue);
    },

    sendQueuedNow(id: string, queuedId: string, options?: { keepReply?: boolean }): Promise<void> {
      // Une précision qui garde la réponse essaie une fois ; sinon elle reste un message ordinaire de la file.
      if (options?.keepReply) return inTurn(id, () => deliver(id, queuedId));
      setQueue(id, (items) => {
        const found = items.find((item) => item.id === queuedId);
        if (!found || found.immediate) return items;
        const rest = items.filter((item) => item !== found);
        return ahead(rest, { ...found, sending: true, immediate: true });
      });
      return inTurn(id, () => pump(id));
    },

    editQueued(id: string, queuedId: string, text: string) {
      if (!text.trim()) throw new Error(messages().agent.store.typeMessage);
      setQueue(id, (items) =>
        items.map((item) =>
          item.id === queuedId && !item.sending ? { ...item, message: { ...item.message, text } } : item,
        ),
      );
    },

    unqueue(id: string, queuedId: string) {
      const found = queued(id).find((item) => item.id === queuedId);
      if (found) setQueue(id, (items) => items.filter((item) => item.id !== queuedId));
      return found?.message;
    },
  };
}

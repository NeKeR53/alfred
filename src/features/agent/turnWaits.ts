/** Attendre la fin du tour d’une conversation, ici ou dans la fenêtre principale qui la fait tourner. */
import { tables } from "./conversationTables";
import type { Turn } from "./model";

const { turnWaiters } = tables;

let remoteWait: ((id: string) => Promise<Turn>) | undefined;

/** Fenêtre secondaire : le tour se termine dans la fenêtre principale, qui l’attend pour elle. */
export function forwardTurnWaits(wait: (id: string) => Promise<Turn>) {
  remoteWait = wait;
}

/** Résout quand le tour en cours de la conversation se termine. */
export function waitForTurn(id: string): Promise<Turn> {
  if (remoteWait) return remoteWait(id);
  return new Promise((resolve) => {
    turnWaiters.set(id, [...(turnWaiters.get(id) ?? []), resolve]);
  });
}

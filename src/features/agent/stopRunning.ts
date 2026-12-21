/**
 * Ce qui tourne pour un fil pendant que son agent ne répond pas (AP-81) : ce qu’il a confié, ses passages
 * d’automatisation. Le bouton « Arrêter » de la saisie l’arrête alors, comme il arrête une réponse.
 */
import { isAutomationRun } from "./backgroundWork";
import { type Conversation, type ConversationHeader, hasNativeAgent } from "./model";
import type { RunningPassage } from "./passages";
import { stopPassage, stopWork } from "./stopWork";
import { useAgents } from "./store";

/** Un worker de `id`, ou une mission qu’il a confiée au fil d’un autre agent, travaille-t-il encore ? */
export function hasEntrustedWork(
  headers: readonly Pick<ConversationHeader, "parent" | "lastStatus">[],
  loaded: Readonly<Record<string, Pick<Conversation, "turns">>>,
  id: string,
): boolean {
  return (
    headers.some((header) => header.parent === id && header.lastStatus === "running") ||
    Object.values(loaded).some((conversation) => {
      const turn = conversation.turns.at(-1);
      return turn?.status === "running" && turn.user.mission?.coordinator === id;
    })
  );
}

/**
 * De quoi arrêter ce qui tourne ; `undefined` si rien ne tourne. Ce que l’agent a confié d’abord. Les passages ne
 * s’arrêtent que s’il ne reste qu’eux : arrêter Alfred ne touche pas aux automatisations (AP-80).
 */
export function useStopRunning(
  thread: Conversation | undefined,
  work: readonly ConversationHeader[],
  passages: readonly RunningPassage[],
): (() => Promise<unknown>) | undefined {
  const id = thread?.thread ? thread.id : undefined;
  const entrusted = useAgents((state) =>
    id ? hasEntrustedWork(state.headers, state.loaded, id) || hasNativeAgent(state.runtime[id]) : false,
  );
  if (!id) return undefined;
  if (entrusted) return () => useAgents.getState().stop(id);
  const runs = work.filter((header) => isAutomationRun(header) && header.lastStatus === "running");
  if (!runs.length && !passages.length) return undefined;
  // Un arrêt refusé se dit déjà (`stopWork.ts`).
  return () => Promise.allSettled([...runs.map(stopWork), ...passages.map((passage) => stopPassage(passage.id))]);
}

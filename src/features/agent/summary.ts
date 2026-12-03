import { useMemo } from "react";
import { messages } from "../../i18n";
import type { AgentSummary } from "../../shell/types";
import type { ConversationHeader, ConversationRuntime } from "./model";
import { listedConversations } from "./pageOrigin";
import { useAgents } from "./store";

/**
 * État visible d’une conversation, repris de OneApp : réponse attendue, en échec, au travail, en attente (messages en
 * file), à consulter. Une question bloquante en fin de réponse attend l’utilisateur ; un tour arrêté resté non lu
 * compte comme un échec ; une conversation lue est en veille.
 */
export type ConversationState = "attention" | "error" | "working" | "waiting" | "done" | "idle";

const STATES: readonly ConversationState[] = ["attention", "error", "working", "waiting", "done", "idle"];

/** Libellé de chaque état, dans la langue en cours au moment de la lecture. */
export const CONVERSATION_STATE_LABEL = Object.defineProperties(
  {} as Record<ConversationState, string>,
  Object.fromEntries(STATES.map((state) => [state, { enumerable: true, get: () => messages().agent.states[state] }])),
);

/** État d’une conversation d’après son en-tête (statut du dernier tour compris) et sa session vivante. */
export function conversationState(
  header: Pick<ConversationHeader, "unread" | "lastStatus" | "pendingQuestion">,
  runtime: ConversationRuntime | undefined,
): ConversationState {
  const lastTurn = header.lastStatus;
  if (runtime && (runtime.approvals.length || runtime.questions.length)) return "attention";
  // Une réponse terminée par une question bloquante attend l’utilisateur, lue ou non, tant que la file est vide.
  if (
    header.pendingQuestion &&
    lastTurn === "done" &&
    (!runtime || (runtime.status === "idle" && !runtime.queued.length))
  )
    return "attention";
  if (runtime && runtime.status !== "idle") return "working";
  if (lastTurn === "running") return "working";
  if (runtime?.queued.length) return "waiting";
  if (!header.unread) return "idle";
  if (lastTurn === "error" || lastTurn === "cancelled") return "error";
  return "done";
}

/**
 * Résumé des conversations pour la pastille du menu, comme l’entrée Agents de OneApp : d’abord celles qui attendent
 * une réponse, sinon celles qui travaillent ou attendent leur tour, sinon celles à consulter (terminées ou en échec).
 * Une conversation de page n’y compte pas : sa page la montre. Les trois compteurs servent au libellé de l’entrée, qui les cite tous.
 */
export function useAgentSummary(): AgentSummary | undefined {
  const headers = useAgents((state) => state.headers);
  const runtime = useAgents((state) => state.runtime);
  return useMemo(() => {
    return agentSummary(listedConversations(headers).map((header) => conversationState(header, runtime[header.id])));
  }, [headers, runtime]);
}

/** Pastille et compteurs à partir des états des conversations visibles. */
export function agentSummary(states: readonly ConversationState[]): AgentSummary | undefined {
  const count = (...wanted: ConversationState[]) => states.filter((state) => wanted.includes(state)).length;
  const counts = {
    attention: count("attention"),
    working: count("working", "waiting"),
    unread: count("done", "error"),
  };
  if (counts.attention) return { state: "attention", count: counts.attention, counts };
  if (counts.working) return { state: "working", count: counts.working, counts };
  return counts.unread ? { state: "done", count: counts.unread, counts } : undefined;
}

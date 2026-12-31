/** Lecture d’une conversation enregistrée, à sa première ouverture : travaux gardés et file d’avant la fermeture compris. */

import { messages } from "../../i18n";
import { InvalidConversationError, validateConversation } from "./conversationValidation";
import { core } from "./core";
import type { AgentTask } from "./harness";
import type { Conversation, ConversationHeader, ConversationRuntime } from "./model";
import type { AgentState } from "./storeTypes";

export const idleRuntime: ConversationRuntime = { status: "idle", approvals: [], queued: [] };

export const loadError = () => messages().agent.store.loadError;

/** En-tête d’une conversation ; le statut du dernier tour y reste, pour la liste et la pastille du menu. */
export function withoutTurns(conversation: Conversation): ConversationHeader {
  const { turns: _turns, ...header } = conversation;
  return header;
}

interface ConversationLoadingDeps {
  current: (id: string) => Conversation | undefined;
  set: (change: Partial<AgentState> | ((state: AgentState) => Partial<AgentState>)) => void;
  restoreTasks: (id: string, saved: readonly AgentTask[]) => void;
  tasksUnread: (id: string, description: string) => void;
}

export function createConversationLoading({ current, set, restoreTasks, tasksUnread }: ConversationLoadingDeps) {
  return async (id: string): Promise<void> => {
    if (current(id)) return;
    let conversation: Conversation;
    let works: { tasks?: readonly AgentTask[]; error?: string };
    try {
      const saved = await core.conversationsGet<unknown>({ id });
      if (saved === null || saved === undefined) return;
      // Les travaux gardés accompagnent la lecture ; ils ne font pas partie de la conversation.
      const { savedTasks, savedTasksError, ...data } = saved as Record<string, unknown>;
      works = { tasks: savedTasks as AgentTask[] | undefined, error: savedTasksError as string | undefined };
      conversation = validateConversation(data);
    } catch (error) {
      set({ loadError: error instanceof InvalidConversationError ? error.message : loadError() });
      return;
    }
    if (current(id)) return;
    // Un tour resté « en cours » vient d’une fermeture d’Alfred au milieu d’une réponse.
    const turns = conversation.turns.map((turn) =>
      turn.status === "running"
        ? {
            ...turn,
            status: "cancelled" as const,
            endedAt: turn.endedAt ?? Date.now(),
            error: turn.error ?? messages().agent.store.interruptedAtClose,
          }
        : turn,
    );
    if (works.tasks?.length) restoreTasks(id, works.tasks);
    if (works.error) tasksUnread(id, works.error);
    const { queued, ...saved } = conversation;
    const restored = { ...saved, turns, lastStatus: turns.at(-1)?.status };
    set((state) => {
      const runtime = state.runtime[id] ?? idleRuntime;
      return {
        loaded: { ...state.loaded, [id]: restored },
        headers: state.headers.map((header) => (header.id === id ? withoutTurns(restored) : header)),
        // La file d’avant la fermeture est rendue, comme dans OneApp ; elle attend l’utilisateur.
        ...(queued?.length && !runtime.queued.length
          ? { runtime: { ...state.runtime, [id]: { ...runtime, queued } } }
          : {}),
      };
    });
  };
}

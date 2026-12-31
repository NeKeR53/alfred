/** Ce qu’un changement d’espace de travail fait aux conversations des agents. */
import { useAgents } from "./store";
import { conversationState } from "./summary";

/** Conversations au travail ou qui attendent une réponse. */
export function busyConversations(): string[] {
  const { headers, runtime } = useAgents.getState();
  return headers
    .filter((header) => !header.archived)
    .filter((header) => {
      const state = conversationState(header, runtime[header.id]);
      return state === "working" || state === "attention";
    })
    .map((header) => header.id);
}

/** Arrête ces conversations, et les enregistre toutes : rien ne s’enregistre dans l’espace suivant. */
export async function leaveConversations(conversations: string[]): Promise<void> {
  const agents = useAgents.getState();
  await Promise.all(conversations.map((id) => agents.cancel(id, { tasks: "later" }).catch(() => undefined)));
  await agents.flush().catch(() => undefined);
}

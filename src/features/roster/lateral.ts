/**
 * Messages entre agents (AP-8) : une question ou une information d’un agent à un autre, gardée par le cœur sous un
 * plafond par paire (`agent_roster.rs`, `ask_agent`, `tell_agent`). La coquille les dépose comme des messages :
 *
 * - la réponse à une question, dans la conversation qui l’a posée ;
 * - une question ou une information, dans la conversation d’échanges de l’agent visé avec l’expéditeur
 *   (« Échanges avec Veille »), créée à la première et rattachée par `roster.lateral.attach`.
 *
 * Le message attend son tour si la conversation travaille (file de la conversation). Seule la fenêtre principale
 * dépose : deux fenêtres déposeraient deux fois.
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { notify } from "../../shell/notifications";
import type { Provider } from "../agent/harness";
import { useAgents } from "../agent/store";

export interface LateralMessage {
  id: string;
  /** Agent qui reçoit, et son nom. */
  agent: string;
  agentName: string;
  /** Agent qui écrit, et son nom. */
  peer: string;
  peerName: string;
  /** Conversation où déposer : celle de la question pour une réponse, sinon celle des échanges ; absente : à créer. */
  conversation: string | null;
  reply: boolean;
  text: string;
  /** Harnais de l’agent visé, pour une conversation d’échanges neuve. */
  provider?: Provider | null;
  model?: string | null;
  effort?: string | null;
}

/** Conversation encore ouverte (chargée, non archivée) ; sinon `undefined`. */
async function usable(id: string | null): Promise<string | undefined> {
  if (!id) return undefined;
  // Une conversation illisible fait échouer le dépôt (notifié) : elle n’est pas prise pour une conversation retirée.
  await useAgents.getState().ensureLoaded(id);
  const conversation = useAgents.getState().loaded[id];
  return conversation && !conversation.archived ? id : undefined;
}

/** Dépose un message : dans sa conversation si elle est encore là, sinon dans une conversation d’échanges neuve. */
export async function deliver(message: LateralMessage): Promise<void> {
  let target = await usable(message.conversation);
  if (!target) {
    const store = useAgents.getState();
    const created = store.create({
      agent: message.agent,
      title: messages().roster.exchangeTitle(message.peerName),
      provider: message.provider ?? undefined,
      model: message.model ?? undefined,
      effort: message.effort ?? undefined,
    });
    await invoke("roster.lateral.attach", { agent: message.agent, peer: message.peer, conversation: created.id });
    target = created.id;
  }
  await useAgents
    .getState()
    .send(target, { text: message.text, attachments: [], contexts: [] }, { messageId: `lateral:${message.id}` });
}

let running: Promise<void> | undefined;

/** Lit les messages en attente et les dépose, un à la fois, dans l’ordre ; un échec se notifie, jamais rejeté. */
export async function deliverPending(): Promise<void> {
  if (running) return running;
  const failed = (error: unknown) =>
    notify({ title: messages().roster.notDelivered, description: errorMessage(error), tone: "error" });
  running = (async () => {
    try {
      const pending = (await invoke<LateralMessage[] | null>("roster.lateral.claim")) ?? [];
      for (const message of pending) await deliver(message).catch(failed);
    } catch (error) {
      failed(error);
    } finally {
      running = undefined;
    }
  })();
  return running;
}

let bound = false;

export function bindLateral() {
  if (bound) return;
  bound = true;
  onNativeEvent("agent:lateral", () => void deliverPending());
  onCoreCatchUp(deliverPending);
  void deliverPending();
}

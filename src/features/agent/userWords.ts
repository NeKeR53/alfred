import { invoke } from "../../lib/native";
import { workAgent } from "./backgroundWork";
import type { UserMessage } from "./model";
import { useAgents } from "./store";

/**
 * Dit au cœur ce que l’utilisateur vient d’écrire ou de choisir lui-même : c’est ainsi qu’une maquette est acceptée
 * (`mockup_gate.rs`). Jamais pour un message envoyé par Alfred (suivi, automatisation, tâche, relance). L’envoi
 * n’attend pas : sans cette note, `place_page` redemande l’accord.
 */
export function noteUserWords(conversation: string, text: string): void {
  void invoke("agents.mockupGate.said", { conversation, text }).catch((error: unknown) =>
    console.error("accord de la maquette", error),
  );
}

/**
 * Un message de l’utilisateur part dans un fil par `send`. La question de la pastille à laquelle ils répondent la quitte
 * tout de suite, et revient si l’envoi échoue (AP-130, `typed.rs`). L’envoi n’attend pas la pastille.
 */
export async function sendAnswer(conversation: string, text: string, send: () => Promise<void>): Promise<void> {
  const { headers, loaded } = useAgents.getState();
  const thread = loaded[conversation];
  const warn = (error: unknown) => console.warn("Réponse dans un fil non dite à la pastille :", error);
  const answered = invoke<string | null>("pill.typed", {
    conversation,
    agent: workAgent(headers, thread ?? {}),
    thread: thread?.thread === true,
    since: thread?.turns.at(-1)?.startedAt ?? 0,
    text,
  }).catch(warn);
  const lastTurn = () => useAgents.getState().loaded[conversation]?.turns.at(-1)?.id;
  const before = lastTurn();
  // `turn` : celui que ces mots viennent d’ouvrir ; glissés dans un tour en cours ou mis en file, aucun (AP-182).
  const settle = (sent: boolean) => {
    const turn = sent && lastTurn() !== before ? lastTurn() : undefined;
    void answered
      .then((question) => (question ? invoke("pill.typed.sent", { question, sent, turn }) : undefined))
      .catch(warn);
  };
  try {
    await send();
  } catch (error) {
    settle(false);
    throw error;
  }
  settle(true);
}

/** Les mots qu’il vient d’écrire ou de choisir partent dans un fil. */
export function sendUserWords(conversation: string, text: string, send: () => Promise<void>): Promise<void> {
  noteUserWords(conversation, text);
  return sendAnswer(conversation, text, send);
}

/**
 * Le seul chemin des mots de l’utilisateur (saisie, pastille, réponse proposée, vue) : remis tout de suite, dans le tour
 * en cours, sans l’arrêter (AP-137). Ce qui vient d’Alfred ou d’un agent passe par `send` et attend son tour.
 */
export function sendUserMessage(conversation: string, message: UserMessage, messageId?: string): Promise<void> {
  return useAgents.getState().send(conversation, message, { now: true, ...(messageId ? { messageId } : {}) });
}

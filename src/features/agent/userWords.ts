import { invoke } from "../../lib/native";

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

/**
 * Consigne jointe à une demande dictée dans la page Agent (AP-11) : l’agent donne la phrase qu’Alfred dira
 * (`alfred say`), au lieu de laisser lire toute sa réponse. Même texte que la pastille (`spoken_context_text`,
 * `src-tauri/src/voice/reply.rs`).
 */
import type { PastedContext, UserMessage } from "../agent/model";

const MAX_SPOKEN = 200;
/** Titre du contexte joint à une demande vocale, le même que le cœur (`SPOKEN_CONTEXT_TITLE`). */
const SPOKEN_TITLE = "Demande vocale";

/** Demande faite à la voix : dictée dans la page Agent (`spoken`), ou dite à la pastille (contexte du cœur). */
export function isSpokenRequest(message: UserMessage | undefined): boolean {
  return Boolean(message?.spoken || message?.contexts.some((context) => context.title === SPOKEN_TITLE));
}

export function spokenContext(): PastedContext {
  return {
    id: `voix-${crypto.randomUUID()}`,
    title: SPOKEN_TITLE,
    text: `Demande faite à la voix : Alfred dira à voix haute la phrase que tu donnes à \`alfred say\` (une ou deux phrases, ${MAX_SPOKEN} caractères au plus, à la première personne, dans la langue de l’utilisateur, sans Markdown, lien ni chemin). Dis seulement l’utile : jamais un brouillon (mail, message), un contenu montré par \`ask_user\`, du code, un tableau, une liste ou un lien. Un brouillon se résume : « J’ai préparé une réponse à Paul. » ; avec \`ask_user\`, la question est dite après ta phrase. Ta réponse écrite reste affichée en entier.`,
    hidden: true,
  };
}

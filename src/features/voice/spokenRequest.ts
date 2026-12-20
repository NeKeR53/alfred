/**
 * Consigne jointe à une demande dictée dans la page Agent (AP-11) : l’agent donne la phrase qu’Alfred dira
 * (`alfred say`), au lieu de laisser lire toute sa réponse. Même texte que la pastille (`spoken_context_text`,
 * `src-tauri/src/voice/reply.rs`).
 */
import type { PastedContext } from "../agent/model";

const MAX_SPOKEN = 200;

export function spokenContext(): PastedContext {
  return {
    id: `voix-${crypto.randomUUID()}`,
    title: "Demande vocale",
    text: `Demande faite à la voix : Alfred dira à voix haute la phrase que tu donnes à \`alfred say\` (une ou deux phrases, ${MAX_SPOKEN} caractères au plus, à la première personne, dans la langue de l’utilisateur, sans Markdown, lien ni chemin). Dis seulement l’utile : jamais un brouillon (mail, message), un contenu montré par \`ask_user\`, du code, un tableau, une liste ou un lien. Un brouillon se résume : « J’ai préparé une réponse à Paul. » ; avec \`ask_user\`, la question est dite après ta phrase. Ta réponse écrite reste affichée en entier.`,
    hidden: true,
  };
}

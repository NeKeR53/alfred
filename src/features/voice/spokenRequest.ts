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
    text: `Demande faite à la voix : donne le résultat à \`alfred say\`, qu’Alfred dira à voix haute à la fin de ton tour (une phrase courte, deux au plus, ${MAX_SPOKEN} caractères au plus, à la première personne, dans la langue de l’utilisateur, sans Markdown, lien ni chemin). Dis seulement ce qu’il attend : « Paul demande le devis pour jeudi. » Pas encore de résultat : n’appelle pas \`alfred say\`. Jamais « je m’en occupe », « je confie à… » ni le récit de tes étapes. Jamais un brouillon (mail, message), un contenu montré par \`ask_user\`, du code, un tableau, une liste ou un lien : il les lit. Avec \`ask_user\`, la question est dite après ta phrase : ne la répète pas. Ta réponse écrite reste affichée en entier.`,
    hidden: true,
  };
}

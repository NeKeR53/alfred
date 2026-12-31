/**
 * Consigne jointe à une demande dictée dans la page Agent (AP-11) : l’agent marque la phrase qu’Alfred dira
 * (`<say>…</say>`, AP-145), au lieu de laisser lire toute sa réponse. Même texte que la pastille
 * (`spoken_context_text`, `src-tauri/src/voice/reply.rs`).
 */

/** Ce que la voix lit d’un message de l’utilisateur, et le contexte qu’elle y joint. */
interface SpokenMessage {
  spoken?: boolean;
  contexts: readonly { title: string }[];
}
interface SpokenContext {
  id: string;
  title: string;
  text: string;
  hidden?: boolean;
}

const MAX_SPOKEN = 200;
/** Titre du contexte joint à une demande vocale, le même que le cœur (`SPOKEN_CONTEXT_TITLE`). */
const SPOKEN_TITLE = "Demande vocale";

/** Demande faite à la voix : dictée dans la page Agent (`spoken`), ou dite à la pastille (contexte du cœur). */
export function isSpokenRequest(message: SpokenMessage | undefined): boolean {
  return Boolean(message?.spoken || message?.contexts.some((context) => context.title === SPOKEN_TITLE));
}

export function spokenContext(): SpokenContext {
  return {
    id: `voix-${crypto.randomUUID()}`,
    title: SPOKEN_TITLE,
    text: `Demande faite à la voix : dans ta réponse finale, entoure de \`<say>…</say>\` la seule phrase qu’Alfred dira à voix haute (une phrase courte, ${MAX_SPOKEN} caractères au plus, à la première personne, dans la langue de l’utilisateur, sans Markdown, lien ni chemin) : « <say>Le chargeur est dans le panier.</say> » Elle fait partie de ta réponse : il la lit aussi, écris-la bien. Marque seulement ce qu’il attend. Pas encore de résultat : aucune marque. Jamais « je m’en occupe », « je confie à… » ni le récit de tes étapes. Jamais un brouillon (mail, message), un contenu montré, du code, un tableau, une liste ou un lien : il les lit. Avec \`ask_user\`, la question est dite après ta phrase et Alfred l’écrit dans la conversation : ne la répète pas.`,
    hidden: true,
  };
}

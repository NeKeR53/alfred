/**
 * Ce qui arrive dans la saisie depuis ailleurs : une citation du relevé, un message remis (file, envoi manqué, reprise),
 * et les collages numérotés qu’il porte.
 */
import { ALFRED_LOCALES, alfredMessages, messages } from "../../i18n";
import { type ComposerDraft, hasDraft, useComposerDrafts } from "./drafts";
import { MAX_ATTACHMENTS } from "./files";
import type { ComposerReference, ComposerReferenceMention } from "./lib/composerReferences";
import type { UserMessage } from "./model";

/** Événement qui demande à la saisie d’une conversation d’ajouter une citation (« Citer dans la réponse »). */
export const QUOTE_EVENT = "alfred:agent-quote";

/** Les collages se numérotent dans l’ordre, comme les cartes « Texte collé N » de OneApp : en retirer un renumérote les suivants. */
export function numberPastes(pastes: ComposerDraft["pastes"]): ComposerDraft["pastes"] {
  let index = 0;
  return pastes.map((paste) => (isPasteTitle(paste.title) ? { ...paste, title: pasteTitle(++index) } : paste));
}

/** Titre d’un collage numéroté, dans la langue en cours. */
export const pasteTitle = (index: number) => `${messages().agent.composer.pasted} ${index}`;

/** Collage numéroté, quelle que soit la langue où il a été nommé. */
export const isPasteTitle = (title: string) =>
  ALFRED_LOCALES.some((locale) => title.startsWith(alfredMessages(locale.id).agent.composer.pasted));

function isMention(reference: ComposerReference): reference is ComposerReferenceMention {
  const { id, offset } = reference as Partial<ComposerReferenceMention>;
  return typeof id === "string" && Number.isInteger(offset);
}

/**
 * Remet un message dans la saisie d’une autre conversation, même pas encore affichée : « Repartir d’ici » depuis un
 * message de l’utilisateur, comme dans OneApp, ouvre la reprise avec ce message prêt à être corrigé et renvoyé.
 */
export async function restoreMessageDraft(conversation: string, message: UserMessage): Promise<void> {
  const drafts = useComposerDrafts.getState();
  if (!drafts.ready) await drafts.load();
  useComposerDrafts.getState().update(conversation, (current) => mergeIntoDraft(message, current));
}

/**
 * Remet un message (de la file, ou dont l’envoi a échoué) dans la saisie : seul s’il n’y a rien d’autre, sinon
 * devant ce qui est déjà écrit, ses pastilles à leur place et celles du brouillon décalées d’autant.
 */
export function mergeIntoDraft(message: UserMessage | ComposerDraft, current: ComposerDraft): ComposerDraft {
  const pastes = "pastes" in message ? message.pastes : message.contexts;
  const references = (message.references ?? []).filter(isMention);
  if (!hasDraft(current))
    return { text: message.text, references, attachments: message.attachments.slice(0, MAX_ATTACHMENTS), pastes };
  const separator = message.text && current.text.trim() ? "\n\n" : "";
  const shift = message.text.length + separator.length;
  return {
    text: `${message.text}${separator}${current.text}`,
    references: [...references, ...current.references.map((item) => ({ ...item, offset: item.offset + shift }))],
    attachments: [
      ...message.attachments,
      ...current.attachments.filter((item) => !message.attachments.some((known) => known.path === item.path)),
    ].slice(0, MAX_ATTACHMENTS),
    pastes: numberPastes([...pastes, ...current.pastes]),
  };
}

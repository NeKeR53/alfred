/**
 * Conversations des listes globales (zone « Alfred » du menu, page Agent, palette, pastille). Les conversations nées
 * d’une page (`origin.agent`) y entrent comme les autres : les pages n’ont plus de section dans le menu.
 */
import type { ConversationHeader } from "./model";

/** Conversations des listes globales : commencées, non archivées, conversations de page comprises. */
export function listedConversations(headers: readonly ConversationHeader[]): ConversationHeader[] {
  return headers.filter((header) => header.started && !header.archived);
}

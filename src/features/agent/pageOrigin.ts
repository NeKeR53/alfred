/**
 * Conversations d’une page (`agents.create` du SDK, page agent d’un module) : elles vivent dans leur page et n’entrent
 * pas dans les listes globales (menu, page Agent, palette, pastille). Leurs délégués suivent leur coordinatrice. Elles
 * restent dans la page, dans les archives des Réglages, et leurs notifications d’attention restent.
 */
import type { ConversationHeader } from "./model";

type Header = Pick<ConversationHeader, "id" | "origin" | "parent">;

/** Conversation d’une page, ou déléguée (à n’importe quel niveau) par une conversation de page. */
export function isPageConversation(header: Header, byId: ReadonlyMap<string, Header>): boolean {
  const seen = new Set<string>();
  for (let current: Header | undefined = header; current && !seen.has(current.id); ) {
    if (current.origin?.agent) return true;
    seen.add(current.id);
    current = current.parent ? byId.get(current.parent) : undefined;
  }
  return false;
}

/** Conversations des listes globales : commencées, non archivées, hors conversations de page. */
export function listedConversations(headers: readonly ConversationHeader[]): ConversationHeader[] {
  const byId = new Map(headers.map((header) => [header.id, header]));
  return headers.filter((header) => header.started && !header.archived && !isPageConversation(header, byId));
}

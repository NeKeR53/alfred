import { openContent, openConversation } from "./core";

/**
 * « Ouvrir » une annonce : son contenu, en grand (AP-113). Sans contenu, la conversation. Avec un contenu qui n’est plus
 * gardé : la conversation si elle est donnée (la cloche, dans l’application), sinon le texte de la carte (AP-149).
 */
export const openAnnounced = (content: string | undefined, conversation?: string, item?: string) =>
  content ? openContent(content, conversation, item) : openConversation(conversation);

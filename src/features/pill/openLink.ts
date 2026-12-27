/**
 * Un lien d’un texte montré par la pastille ou la grande vue : une adresse web ou de mail, rien d’autre. Ouvert, il prend
 * la place de la vue : le cœur la ferme, sans répondre à sa question (AP-166).
 */
import { markdownUrl } from "../agent/lib/markdown";
import { followPillLink } from "./api";
import { sayError } from "./store";

export const openLink = (href: string) => {
  const url = markdownUrl(href);
  if (url) void followPillLink(url).catch(sayError);
};

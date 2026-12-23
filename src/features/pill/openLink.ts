/** Un lien d’un texte montré par la pastille ou la grande vue : une adresse web ou de mail, rien d’autre. */
import { followLink } from "../agent/files";
import { markdownUrl } from "../agent/lib/markdown";

export const openLink = (href: string) => {
  const url = markdownUrl(href);
  if (url) void followLink(url, "");
};

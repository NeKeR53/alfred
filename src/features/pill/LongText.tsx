/** Réponse longue lue dans la carte de la pastille (AP-54) : mise en forme, liens web cliquables. */
import { Markdown, type MarkdownMark } from "socle-ui/markdown";
import { followLink } from "../agent/files";
import { markdownUrl } from "../agent/lib/markdown";

export const openLink = (href: string) => {
  const url = markdownUrl(href);
  if (url) void followLink(url, "");
};

/**
 * Un retour à la ligne reste un retour à la ligne : la signature et l’adresse d’un mail ne se recollent pas (AP-113). Un
 * bloc de code garde ses lignes telles quelles.
 */
export function keepLines(text: string): string {
  let code = false;
  return text
    .split(/\r?\n/)
    .map((line) => {
      const fence = /^\s*(```|~~~)/.test(line);
      if (fence) code = !code;
      return fence || code || line.trim() === "" ? line : `${line.trimEnd()}  `;
    })
    .join("\n");
}

export default function LongText({ text, marks }: { text: string; marks?: readonly MarkdownMark[] }) {
  return (
    <Markdown headingLevel={3} onLinkPress={openLink} {...(marks ? { marks } : {})}>
      {keepLines(text)}
    </Markdown>
  );
}

/** Réponse longue lue dans la carte de la pastille (AP-54) : mise en forme, liens web cliquables. */
import { Markdown } from "socle-ui/markdown";
import { followLink } from "../agent/files";
import { markdownUrl } from "../agent/lib/markdown";

const openLink = (href: string) => {
  const url = markdownUrl(href);
  if (url) void followLink(url, "");
};

export default function LongText({ text }: { text: string }) {
  return (
    <Markdown headingLevel={3} onLinkPress={openLink}>
      {text}
    </Markdown>
  );
}

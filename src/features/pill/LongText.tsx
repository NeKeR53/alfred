/** Réponse longue lue dans la carte de la pastille (AP-54) : mise en forme, liens web cliquables. */
import { Link } from "socle-ui";
import { Markdown, type MarkdownMark } from "socle-ui/markdown";
import { imageFromLink } from "../agent/lib/agentFileLinks";
import { isLocalImageReference, loadConversationImage } from "../agent/lib/chatImages";
import { LoadedImage } from "../agent/transcript/LoadedImage";
import { openLink } from "./openLink";
import { shortUrl } from "./reading/text";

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

export interface LongTextProps {
  text: string;
  marks?: readonly MarkdownMark[];
  /** Montre les images du disque ; un chemin court part de ce dossier. Absent : une image reste un lien. */
  imagesFrom?: string;
}

export default function LongText({ text, marks, imagesFrom }: LongTextProps) {
  const load = (path: string) => loadConversationImage(imagesFrom ?? "", path);
  // Une image du réseau ne se charge pas : son lien reste, et s’ouvre d’un clic.
  const renderImage = (address: string, alt: string) => {
    const path = imageFromLink(address);
    if (isLocalImageReference(path) || path.startsWith("data:"))
      return <LoadedImage reference={path} alt={alt} load={load} />;
    return <Link onPress={() => openLink(address)}>{alt || shortUrl(address)}</Link>;
  };
  return (
    <Markdown
      headingLevel={3}
      onLinkPress={openLink}
      {...(marks ? { marks } : {})}
      {...(imagesFrom === undefined ? {} : { renderImage })}
    >
      {keepLines(text)}
    </Markdown>
  );
}

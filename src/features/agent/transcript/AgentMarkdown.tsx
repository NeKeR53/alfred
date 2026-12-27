import { memo } from "react";
import { ImageThumbnail, Text } from "socle-ui";
import { Markdown, type MarkdownSpoken } from "socle-ui/markdown";
import { mermaidRenderer } from "socle-ui/mermaid";
import { useT } from "../../../i18n";
import { followLink } from "../files";
import { fileFromLink, imageFromLink, linkAgentFiles } from "../lib/agentFileLinks";
import { chatImageUrl, isLocalImageReference } from "../lib/chatImages";
import { contentFromLink, openContent } from "../lib/contentLinks";
import { markdownUrl } from "../lib/markdown";
import { isViewLink } from "../lib/viewLinks";
import { LoadedImage } from "./LoadedImage";
import { useConversationResources } from "./resources";

/**
 * Texte d’un message de la conversation, repris de `MarkdownText` de OneApp : chemins de fichiers cliquables, schémas
 * Mermaid, images `data:`, `https` et images locales de l’espace, agrandissables. Seuls les liens web, de courriel, de
 * fichier, de vue (`vue:module/vue`) et de contenu montré (`#contenu:`) s’ouvrent ; le HTML écrit dans le message est ignoré (`Markdown` de Socle).
 */
export const AgentMarkdown = memo(function AgentMarkdown({
  text,
  cwd,
  spoken,
}: {
  text: string;
  cwd: string;
  /** La phrase de ce texte dite à voix haute (AP-145). */
  spoken?: MarkdownSpoken | undefined;
}) {
  const t = useT();
  const { loadImage, openView } = useConversationResources();
  const onLinkPress = (href: string) => {
    if (openView && isViewLink(href)) return openView(href);
    const content = contentFromLink(href);
    if (content) return void openContent(content);
    const file = fileFromLink(href);
    if (file) return void followLink(file, cwd);
    const url = markdownUrl(href);
    if (url) void followLink(url, cwd);
  };
  const renderImage = (address: string, alt: string) => {
    const src = imageFromLink(address);
    if (loadImage && isLocalImageReference(src)) return <LoadedImage reference={src} alt={alt} load={loadImage} />;
    const url = chatImageUrl(src);
    return url ? (
      <ImageThumbnail src={url} alt={alt || t.agent.files.image} />
    ) : (
      <Text as="span" tone="muted">
        {[alt, t.agent.files.imageUnavailable].filter(Boolean).join(" · ")}
      </Text>
    );
  };
  const linked = linkAgentFiles(text, { views: openView !== undefined });
  return (
    <Markdown
      headingLevel={3}
      onLinkPress={onLinkPress}
      renderCode={mermaidRenderer}
      renderImage={renderImage}
      spoken={spoken}
    >
      {linked}
    </Markdown>
  );
});

/** Une page HTML du disque, nettoyée par socle-ui : ni script, ni réseau. Ses images se cherchent dans son dossier ;
 * le socle masque celle qui manque. */
import { HtmlContent } from "socle-ui";
import { isLocalImageReference, loadConversationImage } from "../../agent/lib/chatImages";
import { openLink } from "../openLink";

export default function WebPage({ html, label, folder }: { html: string; label: string; folder: string }) {
  return (
    <HtmlContent
      html={html}
      label={label}
      onLink={openLink}
      // Une image d’Internet reste masquée : rien n’est demandé au réseau, donc pas de bouton « Afficher les images ».
      imagesAllowed
      resolveImage={(src) => (isLocalImageReference(src) ? loadConversationImage(folder, src) : null)}
    />
  );
}

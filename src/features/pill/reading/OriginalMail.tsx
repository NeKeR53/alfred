/** Le HTML d’un mail tel qu’il est arrivé, nettoyé par socle-ui : ni script, ni image distante sans demande. */
import { HtmlContent } from "socle-ui";
import { openLink } from "../LongText";

export default function OriginalMail({ html, label }: { html: string; label: string }) {
  return <HtmlContent html={html} label={label} onLink={openLink} />;
}

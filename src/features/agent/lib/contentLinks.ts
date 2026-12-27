/**
 * Liens vers un contenu montré par la pastille (AP-167) : le fil garde « À voir : [titre](#contenu:<id>) »
 * (`pill/tell.rs`). Un clic le rouvre en grand.
 */
import { messages } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import { notify } from "../../../shell/notifications";
import { openAnnounced } from "../../pill/api";

const HREF = "#contenu:";

export const contentFromLink = (href: string) => (href.startsWith(HREF) ? href.slice(HREF.length) : null);

/** Sans contenu à montrer, c’est dit : il n’est plus gardé. */
export async function openContent(content: string) {
  try {
    const view = await openAnnounced(content);
    if (!view.preview) notify({ title: messages().agent.files.contentGone, tone: "info" });
  } catch (error) {
    notify({ title: errorMessage(error), tone: "error" });
  }
}

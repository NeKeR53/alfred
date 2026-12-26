/** « Demander à Alfred », quand la recherche des Réglages ne trouve rien : le texte tapé part dans son fil, qui s’ouvre. */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useAgents } from "../agent/store";
import { ensureThread } from "../agent/threadActions";
import { sendUserMessage } from "../agent/userWords";

export async function askAlfred(text: string): Promise<void> {
  // La page d’Alfred s’affiche tout de suite ; son fil se trouve ensuite.
  useShell.getState().setView({ kind: "agent" });
  try {
    const thread = await ensureThread();
    await useAgents.getState().open(thread);
    await sendUserMessage(thread, { text, attachments: [], contexts: [] });
  } catch (failure) {
    notify({ title: messages().rubrics.askFailed, description: errorMessage(failure), tone: "error" });
  }
}

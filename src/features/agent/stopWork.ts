/**
 * « Arrêter » un travail de fond depuis le fil de son agent (AP-66). Le cœur arrête : la fenêtre qui fait tourner la
 * conversation n’est pas toujours celle qu’on regarde. Un arrêt refusé se dit, et le bouton revient.
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { stopTask } from "../pill/activities";
import { isAutomationRun } from "./backgroundWork";
import type { ConversationHeader } from "./model";

const AUTOMATION = "automation:";

export async function told(stop: () => Promise<{ stopped: boolean; message?: string | null }>) {
  try {
    const { stopped, message } = await stop();
    if (!stopped) throw new Error(message ?? messages().pill.activities.stopFailed);
  } catch (error) {
    notify({ title: messages().agentPanel.now.notStopped, description: errorMessage(error), tone: "error" });
    // Le bouton revient : rien n’a été arrêté.
    throw error;
  }
}

/** Un passage d’automatisation finit alors arrêté, et non en échec ; une tâche confiée arrête son tour. */
export const stopWork = (header: Pick<ConversationHeader, "id" | "origin">) =>
  told(async () => {
    if (isAutomationRun(header)) {
      const id = header.origin?.reference.slice(AUTOMATION.length);
      const passage = await invoke<{ stopped: boolean }>("automations.stop", { id, conversation: header.id });
      if (passage?.stopped) return passage;
    }
    return stopTask(header.id);
  });

/** Un passage sans conversation : ses étapes appellent des fonctions. Déjà fini, il n’y a plus rien à arrêter. */
export const stopPassage = (id: string) =>
  told(async () => {
    await invoke("automations.stop", { id });
    return { stopped: true };
  });

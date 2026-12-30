/**
 * Ce qu’un agent change par `alfred app` (AP-172) et que cette fenêtre garde en mémoire : les conversations, que la
 * fenêtre change elle-même par le chemin du menu (`app:conversation`), et les préférences, qu’elle relit
 * (`settings:changed`). La fenêtre principale seule répond : les autres suivent.
 */

import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { useAppearanceStore } from "../../shell/appearance";
import { notify } from "../../shell/notifications";
import { isSecondaryWindow } from "../../shell/pageWindowMode";
import { useShortcuts } from "../../shell/shortcuts";
import { useShell } from "../../shell/store";
import { useAgents } from "./store";

interface ConversationRequest {
  requestId: string;
  action: "change" | "delete";
  id: string;
  title?: string | null;
  archived?: boolean | null;
}

async function changeConversation({ action, id, title, archived }: ConversationRequest) {
  const agents = useAgents.getState();
  if (action === "delete") {
    await agents.remove(id);
    return { deleted: id };
  }
  await agents.ensureLoaded(id);
  if (!useAgents.getState().loaded[id]) throw new Error(`Conversation introuvable : ${id}`);
  if (title) await agents.rename(id, title);
  if (archived === true) await agents.archive(id);
  if (archived === false) await agents.unarchive(id);
  return { changed: id };
}

function reread(key: string, value: unknown) {
  if (key === "appearance.theme") {
    useShell.getState().setTheme(value === "light" || value === "dark" ? value : null);
  } else if (key.startsWith("appearance.")) {
    void useAppearanceStore.getState().load();
  } else if (key === "shell.shortcuts") {
    useShortcuts
      .getState()
      .load()
      .catch((error: unknown) => notify({ title: errorMessage(error), tone: "error", dedupeKey: "raccourcis-relus" }));
  } else if (key === "shell.sidebarCollapsed" && typeof value === "boolean") {
    useShell.setState({ sidebarCollapsed: value });
  }
}

export function bindAgentApp() {
  if (isSecondaryWindow()) return;
  onNativeEvent("app:conversation", async (payload) => {
    const request = payload as ConversationRequest;
    const { requestId } = request;
    try {
      if (!(await invoke<boolean>("ui.claim", { requestId }))) return;
    } catch (error) {
      // Pas de réservation : le cœur dit à l’agent que la fenêtre n’a rien changé, à l’échéance.
      console.warn("Changement de conversation non réservé :", errorMessage(error));
      return;
    }
    changeConversation(request).then(
      (result) => invoke("ui.resolve", { requestId, result }),
      (error: unknown) => invoke("ui.resolve", { requestId, error: errorMessage(error) }),
    );
  });
  onNativeEvent("settings:changed", (payload) => {
    const { key, value } = payload as { key: string; value: unknown };
    reread(key, value);
  });
}

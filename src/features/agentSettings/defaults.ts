/** Choix par défaut des agents (harnais, modèles, autorisations), partagés par Réglages › Agents et Réglages › Modèles. */
import { useEffect } from "react";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { type AgentDefaults, useAgents } from "../agent/store";

/** Réglage immédiat : un échec remet la valeur précédente et remonte l’erreur. */
async function saveDefaults(next: AgentDefaults) {
  const previous = useAgents.getState().defaults;
  try {
    await useAgents.getState().setDefaults(next);
  } catch (error) {
    useAgents.setState({ defaults: previous });
    throw error;
  }
}

export function useAgentDefaults() {
  const defaults = useAgents((state) => state.defaults);
  const ready = useAgents((state) => state.ready);
  useEffect(() => {
    if (!ready)
      void useAgents
        .getState()
        .load()
        .catch((error) =>
          notify({ title: messages().agent.chat.loadFailed, description: errorMessage(error), tone: "error" }),
        );
  }, [ready]);
  return { defaults, save: saveDefaults };
}

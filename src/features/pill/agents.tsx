/**
 * Agents au travail, dans la ligne de la pastille (`agents` de `FloatingPill`) : tous sauf Alfred, dont l’avatar ouvre
 * déjà la pastille.
 */
import type { FloatingAgent } from "socle-ui";
import { AGENT_HUE, AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT } from "../roster/ids";
import { useActivities } from "./activities";

export function useWorkingAgents(): FloatingAgent[] {
  const workers = useActivities((state) => state.view.workers);
  return (workers ?? [])
    .filter((worker) => worker.id !== ALFRED_AGENT)
    .map((worker) => ({
      id: worker.id,
      name: worker.name,
      hue: AGENT_HUE,
      icon: <AgentIcon id={worker.id} size={14} />,
    }));
}

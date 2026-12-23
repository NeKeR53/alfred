/**
 * Automatisations d’un agent : une seule règle pour son panneau et pour sa fiche, sinon l’un en montre et l’autre non.
 */
import type { AutomationItem } from "../automations/api";
import { ALFRED_AGENT, BUILDER_AGENT } from "./ids";
import type { RosterAgent } from "./store";

/** Agent que lance l’étape agent d’une action déterministe (A-21) : Alfred sans `id` ; `null` sans étape agent ou pour une page. */
function stepAgentOf(item: AutomationItem): string | null {
  if (item.action.kind !== "steps") return null;
  const agent = item.action.steps.at(-1)?.agent;
  if (!agent || agent.page) return null;
  return agent.id ?? ALFRED_AGENT;
}

/** Automatisation agentique, hors page : la seule qu’une fiche peut prendre pour déclencheur. */
export function isAgentRun(item: AutomationItem): boolean {
  return item.action.kind === "agent" && !item.action.page;
}

/**
 * Celles dont l’agent est responsable (A-27, le cœur le dit dans `owner`), puis celles qui le lancent (déclencheurs de
 * sa fiche, étape agent qui le vise, A-21 et A-25). Sans `owner` (cœur d’avant A-27) : pour Alfred, les automatisations
 * agentiques qu’aucune fiche ne réclame.
 */
export function automationsOf(
  card: Pick<RosterAgent, "id" | "triggers">,
  agents: readonly Pick<RosterAgent, "triggers">[],
  automations: readonly AutomationItem[],
): AutomationItem[] {
  if (card.id === BUILDER_AGENT) return [];
  const claimed = new Set(agents.flatMap((agent) => agent.triggers));
  const launches = (item: AutomationItem) =>
    card.id === ALFRED_AGENT
      ? (isAgentRun(item) && !item.owner && !claimed.has(item.id)) || stepAgentOf(item) === ALFRED_AGENT
      : card.triggers.includes(item.id) || stepAgentOf(item) === card.id;
  return automations.filter((item) => item.owner === card.id || launches(item));
}

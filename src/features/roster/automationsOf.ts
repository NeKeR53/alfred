/**
 * Automatisations d’un agent : une seule règle pour son panneau et pour sa fiche, sinon l’un en montre et l’autre non.
 * L’agent en est responsable, Alfred compris (AP-140). Le cœur donne toujours le responsable (`owner`, A-27) : celui
 * choisi, sinon l’agent du script, sinon la fiche qui la nomme, sinon Alfred.
 */
import type { AutomationItem } from "../../lib/automationTypes";
import { ALFRED_AGENT, BUILDER_AGENT } from "./ids";

export function automationsOf(agent: string, automations: readonly AutomationItem[]): AutomationItem[] {
  if (agent === BUILDER_AGENT) return [];
  return automations.filter((item) => (item.owner ?? ALFRED_AGENT) === agent);
}

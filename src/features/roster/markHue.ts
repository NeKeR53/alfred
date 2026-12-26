import { ALFRED_AGENT } from "./ids";
import type { RosterAgent } from "./store";

/** Teinte d’un agent qui n’a pas choisi la sienne, comme dans le menu. */
const DEFAULT_HUE = "steel";

/** Teinte de son carré. Aucune pour un logo, ni pour Alfred : le sien est à l’encre du texte (AP-107). */
export function markHue(agent: Pick<RosterAgent, "id" | "iconUrl" | "hue">) {
  return agent.iconUrl || agent.id === ALFRED_AGENT ? undefined : (agent.hue ?? DEFAULT_HUE);
}

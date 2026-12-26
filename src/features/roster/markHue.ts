import { ALFRED_AGENT } from "./ids";
import type { RosterAgent } from "./store";

/** Teinte du trait de son icône (D-880). Aucune sans couleur choisie, pour un logo, ni pour Alfred : l’encre du texte. */
export function markHue(agent: Pick<RosterAgent, "id" | "iconUrl" | "hue">) {
  return agent.iconUrl || agent.id === ALFRED_AGENT ? undefined : (agent.hue ?? undefined);
}

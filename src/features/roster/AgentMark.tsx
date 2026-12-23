/** Carré d’un agent, celui de son entrée du menu : qui fait la tâche, dans une liste qui en mêle plusieurs. */
import { Sidebar } from "socle-ui";
import { AgentLogoIcon } from "./agentLogo";
import { ALFRED_AGENT } from "./ids";
import type { RosterAgent } from "./store";

/** Teinte d’un agent qui n’a pas choisi la sienne, comme dans le menu. */
const DEFAULT_HUE = "steel";

/** Teinte de son carré. Aucune pour un logo, ni pour Alfred : le sien est à l’encre du texte (AP-107). */
export function markHue(agent: Pick<RosterAgent, "id" | "iconUrl" | "hue">) {
  return agent.iconUrl || agent.id === ALFRED_AGENT ? undefined : (agent.hue ?? DEFAULT_HUE);
}

export function AgentMark({ agent }: { agent: Pick<RosterAgent, "id" | "icon" | "iconUrl" | "hue"> }) {
  const hue = markHue(agent);
  return (
    <Sidebar.Mark
      icon={<AgentLogoIcon id={agent.id} icon={agent.icon} iconUrl={agent.iconUrl} size={14} />}
      {...(hue ? { hue } : {})}
      {...(agent.iconUrl ? { logo: true } : {})}
    />
  );
}

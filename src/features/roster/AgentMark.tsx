/** Carré d’un agent, celui de son entrée du menu : qui fait la tâche, dans une liste qui en mêle plusieurs. */
import { Sidebar } from "socle-ui";
import { AgentLogoIcon } from "./agentLogo";
import type { RosterAgent } from "./store";

/** Teinte d’un agent qui n’a pas choisi la sienne, comme dans le menu. */
export const DEFAULT_HUE = "steel";

export function AgentMark({ agent }: { agent: Pick<RosterAgent, "id" | "icon" | "iconUrl" | "hue"> }) {
  return (
    <Sidebar.Mark
      icon={<AgentLogoIcon id={agent.id} icon={agent.icon} iconUrl={agent.iconUrl} size={14} />}
      hue={agent.hue ?? DEFAULT_HUE}
      {...(agent.iconUrl ? { logo: true } : {})}
    />
  );
}

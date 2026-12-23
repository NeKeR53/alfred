/** Réglages › Agents : vos agents, ce qu’ils font sans demander, la reprise de leur fil, puis les conversations archivées. */
import type { SettingsSection } from "socle-ui";
import { useAgentSections } from "../../agentSettings/AgentSettings";
import { useRosterSection } from "../../roster/RosterSettings";

const KEPT = ["autonomy", "sessions", "archived"];

export function useAgentsRubric(): SettingsSection[] {
  const roster = useRosterSection();
  return [roster, ...useAgentSections().filter((section) => KEPT.includes(section.id))];
}

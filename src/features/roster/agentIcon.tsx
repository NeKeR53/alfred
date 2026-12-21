/**
 * Icône et teinte d’un agent hors du menu, les mêmes que dans la section Agents : la clochette d’Alfred, le marteau de
 * Builder, l’icône d’agent pour chaque fiche. Sans store ni lecture : la fenêtre de la pastille s’en sert aussi.
 */
import { Bot, ConciergeBell, Hammer } from "lucide-react";
import { ALFRED_AGENT, BUILDER_AGENT } from "./ids";

export const AGENT_HUE = "steel";

export function AgentIcon({ id, size }: { id: string; size: number }) {
  if (id === ALFRED_AGENT) return <ConciergeBell size={size} aria-hidden="true" />;
  if (id === BUILDER_AGENT) return <Hammer size={size} aria-hidden="true" />;
  return <Bot size={size} aria-hidden="true" />;
}

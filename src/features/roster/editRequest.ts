/**
 * « Fiche » dans le panneau d’un agent (AP-17) : ouvre Réglages › Agent, la fiche de l’agent ouverte dans son
 * formulaire. Alfred et Builder n’ont pas de formulaire : la rubrique s’ouvre seule. La demande attend que la liste
 * des agents soit lue (`useRosterSection`), puis s’efface.
 */
import { create } from "zustand";
import { openSettings } from "../settings/open";

export const useAgentCardRequest = create<{ agent: string | null }>(() => ({ agent: null }));

export function openAgentCard(agent: string) {
  useAgentCardRequest.setState({ agent });
  openSettings("agents");
}

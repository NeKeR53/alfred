/**
 * « Fiche » dans le panneau d’un agent (AP-17) : ouvre Réglages › Agent, la fiche de l’agent ouverte dans son
 * formulaire. Alfred et Builder n’ont pas de formulaire : la rubrique s’ouvre seule. La demande attend que la liste
 * des agents soit lue (`useRosterRubric`), puis s’efface.
 *
 * « Remplir la fiche », sur la page « Nouvel agent » (AP-105) : la même rubrique, avec une fiche vide.
 */
import { create } from "zustand";
import { openSettings } from "../../shell/openSettings";

export const useAgentCardRequest = create<{ agent: string | null; creating: boolean }>(() => ({
  agent: null,
  creating: false,
}));

export function openAgentCard(agent: string) {
  useAgentCardRequest.setState({ agent });
  openSettings("agents");
}

export function openNewAgentCard() {
  useAgentCardRequest.setState({ creating: true });
  openSettings("agents");
}

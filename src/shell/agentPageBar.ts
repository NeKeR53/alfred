/**
 * Ce qu’une page agent de module place dans la barre du haut : le nom de sa conversation ouverte et ses actions, au
 * lieu d’un second en-tête sous la barre. Seule la page affichée y écrit.
 */
import type { Action } from "socle-ui";
import { create } from "zustand";

export interface AgentPageBar {
  /** Nom de la conversation ; absent tant qu’aucune n’est chargée : la barre garde le nom de la section. */
  title?: string;
  actions: Action[];
}

export const useAgentPageBars = create<{ bars: Record<string, AgentPageBar> }>(() => ({ bars: {} }));

/** Pose la barre d’une page ; renvoie son retrait, sans effet si une autre barre l’a remplacée. */
export function setAgentPageBar(reference: string, bar: AgentPageBar): () => void {
  useAgentPageBars.setState(({ bars }) => ({ bars: { ...bars, [reference]: bar } }));
  return () =>
    useAgentPageBars.setState(({ bars }) => {
      if (bars[reference] !== bar) return { bars };
      const { [reference]: _, ...rest } = bars;
      return { bars: rest };
    });
}

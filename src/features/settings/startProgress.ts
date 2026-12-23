/**
 * Avancée de « Premiers pas » : le menu des Réglages la lit sans ouvrir la rubrique et sans aucune commande. Gardée sur
 * cet ordinateur. Un parcours fini le reste : un compte ajouté plus tard ne fait pas revenir l’entrée.
 */
import { create } from "zustand";

const KEY = "alfred.premiers-pas";

export interface StartProgress {
  /** Espace où les étapes ont été comptées : l’avancée d’un autre espace ne s’affiche pas. */
  space: string;
  done: number;
  total: number;
}

interface StartState {
  progress?: StartProgress;
  finished: boolean;
}

function read(): StartState {
  try {
    const kept = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<StartState> | null;
    return { progress: kept?.progress, finished: kept?.finished === true };
  } catch (error) {
    console.warn("Avancée des premiers pas non lue :", error);
    return { finished: false };
  }
}

export const useStartProgress = create<StartState>(read);

export function rememberStart(progress: StartProgress) {
  const { progress: known, finished } = useStartProgress.getState();
  const next = { progress, finished: finished || progress.done >= progress.total };
  const same = known?.space === progress.space && known.done === progress.done && known.total === progress.total;
  if (same && next.finished === finished) return;
  useStartProgress.setState(next);
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch (error) {
    console.warn("Avancée des premiers pas non gardée :", error);
  }
}

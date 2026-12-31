/**
 * Avancée de « Premiers pas » : le menu des Réglages la lit sans ouvrir la rubrique et sans aucune commande. Gardée sur
 * cet ordinateur. Un parcours fini le reste : un compte ajouté plus tard ne fait pas revenir l’entrée.
 */

import { create } from "zustand";
import { localStore } from "../../lib/localStore";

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
  /** Questions répondues sans rien changer aux réglages : l’IA reste ici, la copie attendra. */
  answered: StartAnswer[];
}

export type StartAnswer = "ai" | "copy";

function read(): StartState {
  try {
    const kept = JSON.parse(localStore.read(KEY) ?? "{}") as Partial<StartState> | null;
    return {
      progress: kept?.progress,
      finished: kept?.finished === true,
      answered: Array.isArray(kept?.answered) ? kept.answered : [],
    };
  } catch (error) {
    console.warn("Avancée des premiers pas non lue :", error);
    return { finished: false, answered: [] };
  }
}

export const useStartProgress = create<StartState>(read);

function keep(next: Partial<StartState>) {
  useStartProgress.setState(next);
  try {
    localStore.write(KEY, JSON.stringify(useStartProgress.getState()));
  } catch (error) {
    console.warn("Avancée des premiers pas non gardée :", error);
  }
}

export function rememberStart(progress: StartProgress) {
  const { progress: known, finished } = useStartProgress.getState();
  const isFinished = finished || progress.done >= progress.total;
  const same = known?.space === progress.space && known.done === progress.done && known.total === progress.total;
  if (same && isFinished === finished) return;
  keep({ progress, finished: isFinished });
}

export function rememberAnswer(answer: StartAnswer) {
  const { answered } = useStartProgress.getState();
  if (!answered.includes(answer)) keep({ answered: [...answered, answer] });
}

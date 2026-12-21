/**
 * Activités en arrière-plan dans la pastille (AP-10, `docs/agents-et-pastille.md`) : ce qu’Alfred fait sans attendre
 * l’utilisateur. Le cœur tient la liste (`src-tauri/src/pill/activities.rs`) ; la fenêtre de la pastille la montre
 * (`pill.activities.state`, événement `pill:activities`). Les niveaux du son d’une écoute arrivent à part
 * (`pill:levels`, 10 fois par seconde) et ne sont lus que par la pastille compacte : la carte d’une question ne se
 * redessine pas à chaque niveau.
 */
import type { FloatingActivityKind } from "socle-ui";
import { create } from "zustand";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { levelOf } from "./store";

export interface PillActivity {
  id: string;
  kind: FloatingActivityKind;
  /** 40 caractères au plus : le cœur refuse plus long, rien n’est coupé ici. */
  label: string;
  detail?: string;
  /** De 0 à 1. */
  progress?: number;
  /** Agent ou partie d’Alfred qui la mène. */
  source: string;
  startedAt: number;
  stoppable: boolean;
  open?: { kind: "conversation" | "page"; target: string };
}

/** Un agent au travail. */
export interface PillWorker {
  id: string;
  name: string;
}

export interface ActivitiesView {
  /** La principale d’abord. */
  activities: PillActivity[];
  /** La pastille compacte doit paraître : réglage allumé, pas cachée par Échap. */
  shown: boolean;
  /** Agents au travail, chacun une fois. */
  workers?: PillWorker[];
}

export const NO_ACTIVITIES: ActivitiesView = { activities: [], shown: false, workers: [] };

/** Une réponse illisible (cœur d’une autre version) n’est pas une liste vide déguisée : elle est écartée. */
export function asView(value: unknown): ActivitiesView | null {
  const view = value as Partial<ActivitiesView> | null;
  if (!view || !Array.isArray(view.activities)) return null;
  return {
    activities: view.activities,
    shown: view.shown === true,
    workers: Array.isArray(view.workers) ? view.workers : [],
  };
}

export const readActivities = () => invoke<ActivitiesView>("pill.activities.state");
export const stopActivity = (id: string) =>
  invoke<{ stopped: boolean; message?: string | null }>("pill.activities.stop", { id });
export const openActivity = (id: string) => invoke<ActivitiesView>("pill.activities.open", { id });
export const hideActivities = () => invoke<ActivitiesView>("pill.activities.hide");
export const readActivitiesSetting = () => invoke<{ show: boolean }>("pill.activities.settings");
export const saveActivitiesSetting = (show: boolean) => invoke<{ show: boolean }>("pill.activities.setShow", { show });

/** Barres du flux du son (D-689 de socle-ui). */
const LEVELS = 7;

interface ActivitiesStore {
  view: ActivitiesView;
  /** Niveaux récents de l’écoute principale, de 0 à 1. */
  levels: number[];
  /** La liste dépliée (clic sur la pastille) ; repliée par Échap, « Replier » ou la fin des activités. */
  expanded: boolean;
  /** Un « Arrêter » refusé : dit dans la pastille, l’activité reste. */
  notice: string | null;
  setExpanded: (expanded: boolean) => void;
  setNotice: (notice: string | null) => void;
  bind: () => () => void;
}

export const useActivities = create<ActivitiesStore>((set, get) => ({
  view: NO_ACTIVITIES,
  levels: [],
  expanded: false,
  notice: null,
  setExpanded: (expanded) => set({ expanded }),
  setNotice: (notice) => set({ notice }),
  bind: () => {
    let fresh = false;
    const apply = (value: unknown) => {
      const view = asView(value);
      if (!view) return;
      fresh = true;
      const main = view.activities[0];
      const previous = get().view.activities[0];
      set({
        view,
        // Une autre écoute principale repart de zéro ; plus d’activité : la liste se replie.
        ...(main?.id !== previous?.id ? { levels: [] } : {}),
        ...(view.activities.length === 0 ? { expanded: false, notice: null } : {}),
      });
    };
    const stopState = onNativeEvent("pill:activities", apply);
    const stopLevels = onNativeEvent("pill:levels", (payload) => {
      const { id, rms } = payload as { id: string; rms: number };
      if (get().view.activities[0]?.id !== id) return;
      set({ levels: [...get().levels, levelOf(rms)].slice(-LEVELS) });
    });
    readActivities().then(
      // Un événement arrivé pendant la lecture est plus récent : il garde la main.
      (view) => {
        if (!fresh) apply(view);
      },
      // Une erreur n’est jamais une absence : la pastille la dit, le prochain événement la remplace.
      (error: unknown) => {
        if (!fresh) set({ notice: errorMessage(error) });
      },
    );
    return () => {
      stopState();
      stopLevels();
    };
  },
}));

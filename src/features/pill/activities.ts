/**
 * Activités en arrière-plan dans la pastille (AP-10, `docs/agents-et-pastille.md`) : ce qu’Alfred fait sans attendre
 * l’utilisateur. Le cœur tient la liste (`src-tauri/src/pill/activities.rs`) ; la fenêtre de la pastille la montre
 * (`pill.activities.state`, événement `pill:activities`). Les niveaux du son d’une écoute arrivent à part
 * (`pill:levels`, 10 fois par seconde) et ne sont lus que par la pastille d’activité : la carte d’une question ne se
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

/** Une tâche en cours d’un agent : une de ses conversations qui travaille. */
export interface PillTask {
  conversation: string;
  title: string;
  /** L’étape en cours. */
  step: string;
  startedAt: number;
}

/** Un agent au travail, et ses tâches. */
export interface PillWorker {
  id: string;
  name: string;
  tasks?: PillTask[];
}

/** Un agent de l’espace, pour son avatar : au travail ou non. */
export interface PillCard {
  id: string;
  name: string;
  icon?: string | null;
}

export interface ActivitiesView {
  /** La principale d’abord. */
  activities: PillActivity[];
  /** La pastille doit paraître : réglage allumé, pas cachée par Échap. */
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
/** Arrête la tâche d’un agent, qu’elle ait une activité ou non. */
export const stopTask = (conversation: string) =>
  invoke<{ stopped: boolean; message?: string | null }>("pill.activities.stopTask", { conversation });
export const openActivity = (id: string) => invoke<ActivitiesView>("pill.activities.open", { id });
export const hideActivities = () => invoke<ActivitiesView>("pill.activities.hide");
export const readActivitiesSetting = () => invoke<{ show: boolean }>("pill.activities.settings");
export const saveActivitiesSetting = (show: boolean) => invoke<{ show: boolean }>("pill.activities.setShow", { show });

/** Barres du flux du son (D-689 de socle-ui). */
const LEVELS = 7;

interface ActivitiesStore {
  view: ActivitiesView;
  /** Agents qui peuvent travailler ici (`roster.list`), Alfred compris ; vide tant que la liste n’est pas lue. */
  roster: PillCard[];
  /** Niveaux récents de l’écoute principale, de 0 à 1. */
  levels: number[];
  /** Un « Arrêter » refusé : dit dans la pastille, l’activité reste. */
  notice: string | null;
  setNotice: (notice: string | null) => void;
  bind: () => () => void;
}

export const useActivities = create<ActivitiesStore>((set, get) => ({
  view: NO_ACTIVITIES,
  roster: [],
  levels: [],
  notice: null,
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
        // Une autre écoute principale repart de zéro ; plus d’activité : l’avis d’arrêt refusé s’en va.
        ...(main?.id !== previous?.id ? { levels: [] } : {}),
        ...(view.activities.length === 0 ? { notice: null } : {}),
      });
    };
    const stopState = onNativeEvent("pill:activities", apply);
    const stopLevels = onNativeEvent("pill:levels", (payload) => {
      const { id, rms } = payload as { id: string; rms: number };
      if (get().view.activities[0]?.id !== id) return;
      set({ levels: [...get().levels, levelOf(rms)].slice(-LEVELS) });
    });
    // Sans le magasin de la coquille, que la pastille ne charge pas. En panne, les avatars connus restent.
    const readRoster = () =>
      void invoke<{ agents?: (PillCard & { available?: boolean })[] } | null>("roster.list").then(
        (list) => {
          if (Array.isArray(list?.agents)) set({ roster: list.agents.filter((agent) => agent.available !== false) });
        },
        (error: unknown) => console.warn("Agents non lus par la pastille :", error),
      );
    const stopRoster = ["roster:changed", "space:changed"].map((event) => onNativeEvent(event, readRoster));
    readRoster();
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
      for (const stop of stopRoster) stop();
    };
  },
}));

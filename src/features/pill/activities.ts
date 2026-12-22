/**
 * Activités en arrière-plan dans la pastille (AP-10, `docs/agents-et-pastille.md`) : ce qu’Alfred fait sans attendre
 * l’utilisateur. Le cœur tient la liste (`src-tauri/src/pill/activities.rs`) ; la fenêtre de la pastille la montre
 * (`pill.activities.state`, événement `pill:activities`). Les niveaux du son d’une écoute arrivent à part
 * (`pill:levels`, 10 fois par seconde) et ne sont lus que par la pastille d’activité : la carte d’une question ne se
 * redessine pas à chaque niveau.
 */
import type { FloatingActivityKind, Hue } from "socle-ui";
import { create } from "zustand";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";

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
export interface PillWorker extends PillCard {
  tasks?: PillTask[];
}

/** Un agent de l’espace, pour son avatar : au travail ou non. */
export interface PillCard {
  id: string;
  name: string;
  icon?: string | null;
  /** Son logo ou son image (D-722), en adresse `data:` (`roster.list`). */
  iconUrl?: string | null;
  /** Sa couleur (D-722), une teinte d’identité de socle-ui. */
  hue?: Hue | null;
  /** Automatisations en échec que l’utilisateur n’a pas encore vues (`roster.list`, A-32). */
  alerts?: number;
}

export interface ActivitiesView {
  /** La principale d’abord. */
  activities: PillActivity[];
  /** Les montrer au repos : réglage allumé, et de quoi montrer. */
  shown: boolean;
  /** Agents au travail, chacun une fois. */
  workers?: PillWorker[];
  /** Agents qui ont travaillé depuis l’ouverture d’Alfred et n’ont plus rien en cours. */
  rested?: PillCard[];
}

export const NO_ACTIVITIES: ActivitiesView = { activities: [], shown: false, workers: [], rested: [] };

/** Une réponse illisible (cœur d’une autre version) n’est pas une liste vide déguisée : elle est écartée. */
export function asView(value: unknown): ActivitiesView | null {
  const view = value as Partial<ActivitiesView> | null;
  if (!view || !Array.isArray(view.activities)) return null;
  return {
    activities: view.activities,
    shown: view.shown === true,
    workers: Array.isArray(view.workers) ? view.workers : [],
    rested: Array.isArray(view.rested) ? view.rested : [],
  };
}

export const readActivities = () => invoke<ActivitiesView>("pill.activities.state");
export const stopActivity = (id: string) =>
  invoke<{ stopped: boolean; message?: string | null }>("pill.activities.stop", { id });
/** Arrête la tâche d’un agent, qu’elle ait une activité ou non. */
export const stopTask = (conversation: string) =>
  invoke<{ stopped: boolean; message?: string | null }>("pill.activities.stopTask", { conversation });
export const openActivity = (id: string) => invoke<ActivitiesView>("pill.activities.open", { id });
export const readActivitiesSetting = () => invoke<{ show: boolean }>("pill.activities.settings");
export const saveActivitiesSetting = (show: boolean) => invoke<{ show: boolean }>("pill.activities.setShow", { show });

interface ActivitiesStore {
  view: ActivitiesView;
  /** Agents qui peuvent travailler ici (`roster.list`), Alfred compris ; vide tant que la liste n’est pas lue. */
  roster: PillCard[];
  /** Un « Arrêter » refusé : dit dans la pastille, l’activité reste. */
  notice: string | null;
  setNotice: (notice: string | null) => void;
  /** Agent, ou Alfred, dont les tâches se lisent. */
  chosen: string | null;
  choose: (agent: string | null) => void;
  bind: () => () => void;
}

export const useActivities = create<ActivitiesStore>((set) => ({
  view: NO_ACTIVITIES,
  roster: [],
  notice: null,
  setNotice: (notice) => set({ notice }),
  chosen: null,
  choose: (chosen) => set({ chosen }),
  bind: () => {
    let fresh = false;
    const apply = (value: unknown) => {
      const view = asView(value);
      if (!view) return;
      fresh = true;
      // Plus d’activité : l’avis d’arrêt refusé s’en va.
      set({ view, ...(view.activities.length === 0 ? { notice: null } : {}) });
    };
    const stopState = onNativeEvent("pill:activities", apply);
    // Sans le magasin de la coquille, que la pastille ne charge pas. En panne, les avatars connus restent.
    const readRoster = () =>
      void invoke<{ agents?: (PillCard & { available?: boolean })[] } | null>("roster.list").then(
        (list) => {
          if (Array.isArray(list?.agents)) set({ roster: list.agents.filter((agent) => agent.available !== false) });
        },
        (error: unknown) => console.warn("Agents non lus par la pastille :", error),
      );
    const stopRoster = ["roster:changed", "space:changed", "space:switched"].map((event) =>
      onNativeEvent(event, readRoster),
    );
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
      for (const stop of stopRoster) stop();
    };
  },
}));

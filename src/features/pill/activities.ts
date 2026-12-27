/**
 * Activités en arrière-plan dans la pastille (AP-10, `docs/agents-et-pastille.md`) : ce qu’Alfred fait sans attendre
 * l’utilisateur. Le cœur tient la liste (`src-tauri/src/pill/activities.rs`) et fait tourner l’icône ; la pastille dit ce
 * qui avance au survol et dans la ligne des agents (`pill.activities.state`, événement `pill:activities`).
 */

import type { Hue } from "socle-ui";
import { create } from "zustand";
import { invoke, onNativeEvent } from "../../lib/native";
import { type AgentDrawing, withDrawing } from "../roster/agentDrawing";

export interface PillActivity {
  id: string;
  kind: "listening" | "reading" | "writing" | "searching" | "waiting" | "working";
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
  /** Son plan entier, s’il en a un. */
  plan?: { text: string; status: "completed" | "inProgress" | "pending" }[];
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
  /** Le dessin de son icône (AP-164). */
  glyph?: AgentDrawing | null;
  /** Sa couleur (D-722), une teinte d’identité de socle-ui. */
  hue?: Hue | null;
  /** Automatisations en échec que l’utilisateur n’a pas encore vues (`roster.list`, A-32). */
  alerts?: number;
}

export interface ActivitiesView {
  /** La principale d’abord. */
  activities: PillActivity[];
  /** Agents au travail, chacun une fois. */
  workers?: PillWorker[];
}

export const NO_ACTIVITIES: ActivitiesView = { activities: [], workers: [] };

/** Une réponse illisible (cœur d’une autre version) n’est pas une liste vide déguisée : elle est écartée. */
export function asView(value: unknown): ActivitiesView | null {
  const view = value as Partial<ActivitiesView> | null;
  if (!view || !Array.isArray(view.activities)) return null;
  return {
    activities: view.activities,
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

interface ActivitiesStore {
  view: ActivitiesView;
  /** Agents qui peuvent travailler ici (`roster.list`), Alfred compris ; vide tant que la liste n’est pas lue. */
  roster: PillCard[];
  bind: () => () => void;
}

export const useActivities = create<ActivitiesStore>((set) => ({
  view: NO_ACTIVITIES,
  roster: [],
  bind: () => {
    let fresh = false;
    const apply = (value: unknown) => {
      const view = asView(value);
      if (!view) return;
      fresh = true;
      set({ view });
    };
    const stopState = onNativeEvent("pill:activities", apply);
    // Sans le magasin de la coquille, que la pastille ne charge pas. En panne, les avatars connus restent.
    const readRoster = () =>
      void invoke<{ agents?: (PillCard & { available?: boolean })[] } | null>("roster.list").then(
        (list) => {
          if (Array.isArray(list?.agents))
            set({ roster: list.agents.filter((agent) => agent.available !== false).map(withDrawing) });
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
      // L’icône tourne par le cœur ; le prochain changement remplace la liste.
      (error: unknown) => console.warn("Activités non lues par la pastille :", error),
    );
    return () => {
      stopState();
      for (const stop of stopRoster) stop();
    };
  },
}));

/**
 * Couche de données des skills : le seul endroit qui appelle `invoke` pour eux (`skills.*` du cœur, `skills.rs`).
 *
 * Chemin de chargement :
 * - premier affichage : la liste vaut `undefined`, les écrans montrent leurs squelettes ; rien n’attend ailleurs ;
 * - lecture locale (disque du poste), une seule commande groupée pour les skills de l’espace et ceux du poste ;
 * - relecture à l’événement `skills:changed` et au changement d’espace ; la dernière liste reste affichée ;
 * - activation : effet immédiat à l’écran, retour en arrière et notification si le cœur refuse ;
 * - panne : `failure` garde le message ; la liste connue reste, jamais remplacée par une liste vide.
 */
import { create } from "zustand";
import { invoke, onNativeEvent } from "../../lib/native";
import { useShell } from "../../shell/store";
import { errorMessage } from "../modules/api";

export interface Skill {
  name: string;
  description?: string | null;
  dir: string;
  path: string;
  active: boolean;
  /** Skill du poste : le harnais qui le lit. */
  origin?: string;
  /** Skill du poste : son dossier parent (« ~/.claude/skills »). */
  folder?: string;
  /** Skill du poste : un skill de ce nom est déjà dans l’espace. */
  inSpace: boolean;
  /** Skill de l’espace : les modules qui s’appuient sur lui. */
  modules?: string[];
  /** Skill de l’espace posé par APM : « APM ». */
  source?: string;
  /** Skill APM : le paquet APM qui l’a apporté (owner/dépôt). */
  package?: string;
  /** Skill APM : le marketplace de skills d’où il vient. */
  marketplace?: string;
  /** Skill APM : sa version sémantique (le tag installé) ; absente, le paquet suit sa branche par défaut. */
  version?: string;
  /** Skill APM : la référence suivie dans apm.yml : une plage (`^1.2.0`) ou une version exacte (`v1.2.0`). */
  range?: string;
  /** Skill de l’espace livré par un module importé : ce module. */
  deliveredBy?: string;
}

export interface SkillsList {
  space: Skill[];
  local: Skill[];
}

export interface SkillCard {
  body: string;
  truncated: boolean;
  files: Array<{ path: string; size: number }>;
  complete: boolean;
}

interface SkillsState {
  list: SkillsList | undefined;
  failure: string | undefined;
  updatedAt: number | undefined;
  load: () => Promise<void>;
  setActive: (name: string, active: boolean) => Promise<void>;
  /** Skill du poste (dossier d’un harnais) : actif pour l’espace sans être importé. */
  setLocalActive: (dir: string, active: boolean) => Promise<void>;
}

let request = 0;

export const useSkills = create<SkillsState>((set) => ({
  list: undefined,
  failure: undefined,
  updatedAt: undefined,
  load: async () => {
    const mine = ++request;
    try {
      const list = await invoke<SkillsList>("skills.list");
      if (mine === request) set({ list, failure: undefined, updatedAt: Date.now() });
    } catch (error) {
      if (mine === request) set({ failure: errorMessage(error) });
    }
  },
  setActive: async (name, active) => {
    const flip = (value: boolean) => (list: SkillsList | undefined) =>
      list && {
        ...list,
        space: list.space.map((skill) => (skill.name === name ? { ...skill, active: value } : skill)),
      };
    // Effet visible tout de suite ; la réponse du cœur ne relit rien (l’événement s’en charge).
    set((state) => ({ list: flip(active)(state.list) }));
    try {
      await invoke("skills.setActive", { name, active });
    } catch (error) {
      set((state) => ({ list: flip(!active)(state.list) }));
      throw error;
    }
  },
  setLocalActive: async (dir, active) => {
    const flip = (value: boolean) => (list: SkillsList | undefined) =>
      list && {
        ...list,
        local: list.local.map((skill) => (skill.dir === dir ? { ...skill, active: value } : skill)),
      };
    set((state) => ({ list: flip(active)(state.list) }));
    try {
      await invoke("skills.setLocalActive", { dir, active });
    } catch (error) {
      set((state) => ({ list: flip(!active)(state.list) }));
      throw error;
    }
  },
}));

export const skillsApi = {
  read: (dir: string) => invoke<SkillCard>("skills.read", { dir }),
  import: (path: string) => invoke<Skill>("skills.import", { path }),
  remove: (name: string) => invoke("skills.remove", { name }),
  /** Écrit `modules/<id>/module.json` pour le skill (sans page) ; rend l’identifiant du module. */
  createModule: (name: string) => invoke<{ module: string }>("skills.createModule", { name }),
};

let users = 0;
let stop: (() => void) | undefined;

/** Démarre la lecture des skills (une fois, quel que soit le nombre d’écrans) ; rend de quoi l’arrêter. */
export function startSkills(): () => void {
  users += 1;
  if (users === 1) {
    const reload = () => void useSkills.getState().load();
    const stops = [
      onNativeEvent("skills:changed", reload),
      useShell.subscribe((state, before) => {
        if (state.snapshot?.path === before.snapshot?.path) return;
        // Un autre espace : les skills du précédent ne s’affichent plus.
        useSkills.setState({ list: undefined, failure: undefined, updatedAt: undefined });
        reload();
      }),
    ];
    reload();
    stop = () => {
      for (const unlisten of stops) unlisten();
    };
  }
  return () => {
    users -= 1;
    if (users === 0) {
      stop?.();
      stop = undefined;
    }
  };
}

/**
 * Profil de la personne (préférence `shell.profile`) : `user` se sert des pages de ses modules et de leurs agents ;
 * `creator` a en plus l’agent Alfred, Activité et Plugins. Tant que la préférence n’est pas lue : `user`.
 */
import { type Profile, useShell } from "../../shell/store";

export type { Profile };

export function useProfile(): Profile {
  return useShell((state) => state.profile ?? "user");
}

export function useIsCreator(): boolean {
  return useShell((state) => state.profile === "creator");
}

/** Hors d’un composant. */
export const isCreator = () => useShell.getState().profile === "creator";

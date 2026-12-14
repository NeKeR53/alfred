/**
 * Profil de la personne (préférence `shell.profile`) : `user` se sert d’Alfred et des pages de ses modules ;
 * `creator` a en plus Plugins et Activité. Tant que la préférence n’est pas lue : `user`.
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

/**
 * Profil de la personne (préférence `shell.profile`) : `user` se sert d’Alfred et des pages de ses modules ;
 * `creator` a en plus Création et Activité. Tant que la préférence n’est pas lue, ou sans le droit d’écrire dans un
 * marketplace (`shell/creatorAccess.ts`) : `user`.
 */
import { isCreator, type Profile, useShell } from "../../shell/store";

export type { Profile };

export function useProfile(): Profile {
  return useShell((state) => (isCreator(state) ? "creator" : "user"));
}

export function useIsCreator(): boolean {
  return useShell(isCreator);
}

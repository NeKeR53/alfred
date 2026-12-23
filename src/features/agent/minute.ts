/**
 * L’heure, à la minute, pour tout le domaine des agents : une seule minuterie, celle des tâches de fond du store
 * (`startBackground`). Un écran qui attend une échéance s’y abonne, au lieu de lancer la sienne.
 */
import { create } from "zustand";

export const MINUTE_MS = 60_000;

export const useMinute = create(() => ({ now: Date.now() }));

/** Une minute de plus. */
export const nextMinute = () => useMinute.setState({ now: Date.now() });

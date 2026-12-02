/**
 * Les éléments suivis de la page Activité, assemblés depuis les stores de chaque domaine. Le hook garde ces stores
 * abonnés tant qu’un composant l’utilise (la page, l’entrée Activité de la barre latérale).
 */
import { useMemo } from "react";
import { useRetain } from "../../shell/domainStore";
import { useShell } from "../../shell/store";
import { automationsStore, unify } from "../automations/store";
import { jobsStore } from "../jobs/store";
import { runsStore } from "../journal/store";
import { keptStore } from "../scripts/store";
import { statesStore } from "../states/store";
import { teamSyncStore } from "../teamSync/store";
import { counts, type Tracked, tracked } from "./track";

const openJobs = jobsStore("*");

/** Tous les stores lus par le Suivi. */
export const TRACK_STORES = [automationsStore, runsStore, statesStore, openJobs, keptStore, teamSyncStore] as const;

export function useTracked(): {
  /** `undefined` tant que les automatisations ne sont pas lues (le reste s’ajoute à son arrivée). */
  items: Tracked[] | undefined;
  /** Les lectures en échec, en clair. */
  errors: string[];
  /** Dernière lecture des automatisations (ms). */
  updatedAt: number | undefined;
} {
  useRetain(...TRACK_STORES);
  const automations = automationsStore.use((state) => state.data);
  const automationsError = automationsStore.use((state) => state.error);
  const updatedAt = automationsStore.use((state) => state.updatedAt);
  const runs = runsStore.use((state) => state.data);
  const states = statesStore.use((state) => state.data);
  const statesError = statesStore.use((state) => state.error);
  const jobs = openJobs.use((state) => state.data);
  const jobsError = openJobs.use((state) => state.error);
  const kept = keptStore.use((state) => state.data);
  const syncs = teamSyncStore.use((state) => state.data);
  const syncError = teamSyncStore.use((state) => state.error);
  const modules = useShell((state) => state.snapshot?.modules);

  const items = useMemo(
    () =>
      automations
        ? tracked({
            automations: unify(automations, runs),
            refreshers: states?.refreshers,
            jobs,
            syncs,
            kept,
            runs,
            modules,
          })
        : undefined,
    [automations, runs, states, jobs, syncs, kept, modules],
  );
  const errors = [
    automationsError && `les automatisations (${automationsError})`,
    statesError && `les états (${statesError})`,
    jobsError && `les tâches de fond (${jobsError})`,
    syncError && `le partage en équipe (${syncError})`,
  ].filter((error): error is string => Boolean(error));
  return { items, errors, updatedAt };
}

/** Ce qui demande l’attention, pour le compteur de l’entrée Activité : les éléments en échec. */
export function useActivityAttention(): number {
  const { items } = useTracked();
  return items ? counts(items).fail : 0;
}

/** « Actualiser » : relit tous les domaines du Suivi. */
export const refreshAll = () => Promise.all(TRACK_STORES.map((store) => store.refresh()));

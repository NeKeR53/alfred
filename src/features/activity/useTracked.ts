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
  /** Ce qui est déjà lu ; `undefined` tant que rien ne l’est. Chaque domaine s’ajoute à son arrivée. */
  items: Tracked[] | undefined;
  /** Vrai quand chaque domaine a répondu (valeur ou échec) : sans élément, il n’y en a vraiment aucun. */
  complete: boolean;
  /** Les lectures en échec, en clair. */
  errors: string[];
  /** Dernière lecture des automatisations (ms). */
  updatedAt: number | undefined;
} {
  useRetain(...TRACK_STORES);
  const automations = automationsStore.useStore((state) => state.data);
  const automationsError = automationsStore.useStore((state) => state.error);
  const updatedAt = automationsStore.useStore((state) => state.updatedAt);
  const runs = runsStore.useStore((state) => state.data);
  const runsError = runsStore.useStore((state) => state.error);
  const states = statesStore.useStore((state) => state.data);
  const statesError = statesStore.useStore((state) => state.error);
  const jobs = openJobs.useStore((state) => state.data);
  const jobsError = openJobs.useStore((state) => state.error);
  const kept = keptStore.useStore((state) => state.data);
  const keptError = keptStore.useStore((state) => state.error);
  const syncs = teamSyncStore.useStore((state) => state.data);
  const syncError = teamSyncStore.useStore((state) => state.error);
  const modules = useShell((state) => state.snapshot?.modules);

  const items = useMemo(
    () =>
      automations || states || jobs || syncs || kept
        ? tracked({
            automations: automations ? unify(automations, runs) : undefined,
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
    keptError && `les scripts gardés (${keptError})`,
    runsError && `les dernières exécutions (${runsError})`,
    syncError && `le partage en équipe (${syncError})`,
  ].filter((error): error is string => Boolean(error));
  const complete = [
    automations ?? automationsError,
    states ?? statesError,
    jobs ?? jobsError,
    kept ?? keptError,
    syncs ?? syncError,
  ].every((answer) => answer !== undefined);
  return { items, complete, errors, updatedAt };
}

/** Ce qui demande l’attention, pour le compteur de l’entrée Activité : les éléments en échec. */
export function useActivityAttention(): number {
  const { items } = useTracked();
  return items ? counts(items).fail : 0;
}

/** « Actualiser » : relit tous les domaines du Suivi. */
export const refreshAll = () => Promise.all(TRACK_STORES.map((store) => store.refresh()));

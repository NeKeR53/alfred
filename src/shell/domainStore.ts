/**
 * Store d’un domaine (automatisations, états, tâches de fond, scripts gardés, journal…) : la seule couche qui appelle
 * `invoke` pour lire ce domaine et qui écoute ses événements (docs/refonte-reglages.md, 2.6). Les composants lisent
 * des sélecteurs.
 *
 * - Lecture à la première abonnée, puis à chaque événement du domaine, **regroupés** : une seule relecture une fois
 *   au calme (250 ms), une seconde au plus après le premier événement. Pendant une lecture, les événements en
 *   demandent une seule autre, à sa fin.
 * - Une action **ne relit pas** : elle applique sa mise à jour optimiste (`patch`), appelle le cœur, et attend
 *   l’événement qu’il émet. En cas d’échec, elle revient en arrière (la fonction rendue par `patch`).
 * - La dernière valeur connue reste en mémoire : une page rouverte s’affiche tout de suite, puis se relit (UI
 *   d’abord). Elle appartient à un espace de travail : un autre espace ouvert, elle est oubliée.
 */
import { useEffect } from "react";
import { create, type StoreApi, type UseBoundStore } from "zustand";
import { errorMessage } from "../lib/errors";
import { spaceCore } from "./core/space";
import { useShell } from "./store";

/** Délai de regroupement des événements, en millisecondes. */
export const GROUP_DELAY = 250;
/** Une rafale continue ne retarde pas la relecture au-delà de cette attente (ms). */
export const GROUP_MAX_WAIT = 1_000;
/** Au-delà, une lecture sans réponse ne retient plus les suivantes (ms). */
const SLOW_READ = 5_000;

/** Le cœur a dû perdre des événements de cette interface (`coreLag.ts`). */
const LAGGED = "events:lagged";

interface DomainState<T> {
  /** Dernière valeur lue ; `undefined` avant la première lecture. */
  data: T | undefined;
  /** Échec de la dernière lecture ; la valeur précédente reste. */
  error: string | undefined;
  /** Une relecture demandée par l’utilisateur (« Actualiser ») est en cours. */
  refreshing: boolean;
  /** Heure de la dernière lecture réussie (ms). */
  updatedAt: number | undefined;
}

export interface DomainStore<T> {
  /**
   * Hook zustand : `store.useStore((state) => state.data)`. Son nom commence par `use` suivi d’une majuscule : React
   * Compiler le reconnaît comme un hook et ne garde pas sa valeur d’un rendu à l’autre. Un store choisi au rendu
   * (`journalStore(filtre)`) se lit par `useStore(store.useStore, sélecteur)` de zustand : un hook fixe, store en
   * argument.
   */
  useStore: UseBoundStore<StoreApi<DomainState<T>>>;
  /** S’abonne : lit si besoin, puis écoute les événements. Rend la fonction de désabonnement. */
  retain: () => () => void;
  /** Relecture demandée (« Actualiser », « Réessayer ») : `refreshing` tant qu’elle dure. */
  refresh: () => Promise<void>;
  /** La valeur n’est plus à jour, même sans abonnée : relecture regroupée, comme pour un événement du domaine. */
  outdate: () => void;
  /**
   * La lecture à attendre pour avoir la valeur à jour : celle demandée, lancée sans attendre son regroupement, celle
   * en cours, ou la première. `undefined` : la valeur gardée vaut. Au-delà de `maxWait`, l’appelant passe.
   */
  pending: (maxWait: number) => Promise<unknown> | undefined;
  /** Mise à jour optimiste de la valeur ; rend le retour arrière (sans effet si une lecture l’a remplacée). */
  patch: (update: (data: T) => T) => () => void;
  /** Remplace la valeur par celle rendue par une action (pas une relecture). */
  set: (data: T) => void;
}

export interface DomainOptions<T> {
  /** Nom, pour les messages et les tests. */
  name: string;
  /** La lecture : seul endroit qui appelle le cœur pour ce domaine. */
  read: () => Promise<T>;
  /** Événements du cœur qui demandent une relecture. */
  events: string[];
  /** Garde seulement les événements qui concernent ce store (un module, par exemple). */
  accept?: (event: string, payload: unknown) => boolean;
  /** Appelée après chaque lecture réussie, avec la valeur d’avant (une notification sur un passage en échec). */
  onRead?: (next: T, previous: T | undefined) => void;
  /** Délai de regroupement ; `GROUP_DELAY` par défaut. */
  delay?: number;
}

/** Tous les stores créés, pour les oublier d’un coup (tests). */
const registry = new Set<() => void>();

/** Oublie les valeurs de tous les stores (tests). */
export function forgetDomainStores() {
  for (const forget of registry) forget();
}
const currentSpace = () => useShell.getState().snapshot?.path ?? "";

export function createDomainStore<T>(options: DomainOptions<T>): DomainStore<T> {
  const useStore = create<DomainState<T>>(() => ({
    data: undefined,
    error: undefined,
    refreshing: false,
    updatedAt: undefined,
  }));
  let holders = 0;
  let stops: Array<() => void> = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Premier événement de la rafale en attente. */
  let waitingSince: number | undefined;
  let request = 0;
  /** Dernière lecture affichée : une réponse plus ancienne, arrivée après elle, ne la remplace pas. */
  let applied = 0;
  /** Début de la dernière lecture en cours. */
  let reading: { id: number; since: number } | undefined;
  /** Événement reçu pendant une lecture : elle a pu lire avant lui. */
  let again = false;
  /** Dernière lecture lancée. */
  let latest: Promise<void> | undefined;
  let space = currentSpace();

  /** Oublie ce qui est en cours : aucune réponse d’avant ne s’affiche plus. */
  const invalidate = () => {
    applied = ++request;
    reading = undefined;
    again = false;
  };

  const read = () => {
    latest = load();
    return latest;
  };

  const load = async () => {
    const current = ++request;
    reading = { id: current, since: Date.now() };
    try {
      const next = await options.read();
      if (current <= applied) return;
      applied = current;
      const previous = useStore.getState().data;
      useStore.setState({ data: next, error: undefined, updatedAt: Date.now() });
      options.onRead?.(next, previous);
    } catch (failure) {
      if (current <= applied) return;
      applied = current;
      useStore.setState({ error: errorMessage(failure) });
    } finally {
      if (reading?.id === current) {
        reading = undefined;
        if (again && holders > 0) {
          again = false;
          schedule();
        }
      }
    }
  };

  const readAfterEvents = () => {
    timer = undefined;
    waitingSince = undefined;
    if (reading && Date.now() - reading.since < SLOW_READ) again = true;
    else void read();
  };

  function schedule() {
    const now = Date.now();
    waitingSince ??= now;
    clearTimeout(timer);
    const left = Math.max(0, waitingSince + GROUP_MAX_WAIT - now);
    timer = setTimeout(readAfterEvents, Math.min(options.delay ?? GROUP_DELAY, left));
  }

  /** Un autre espace de travail : la valeur gardée ne vaut plus. */
  const forgetIfMoved = () => {
    const now = currentSpace();
    if (now === space) return false;
    space = now;
    invalidate();
    useStore.setState({ data: undefined, error: undefined, updatedAt: undefined });
    return true;
  };

  const start = () => {
    forgetIfMoved();
    void read();
    stops = options.events.map((event) =>
      spaceCore.onEvent(event, (payload) => {
        if (!options.accept || options.accept(event, payload)) schedule();
      }),
    );
    // Des événements ont été perdus pour cette interface, les siens peut-être.
    if (!options.events.includes(LAGGED)) stops.push(spaceCore.onEvent(LAGGED, schedule));
    stops.push(
      useShell.subscribe((state, before) => {
        if (state.snapshot?.path !== before.snapshot?.path && forgetIfMoved()) void read();
      }),
    );
  };

  const stop = () => {
    clearTimeout(timer);
    timer = undefined;
    waitingSince = undefined;
    for (const off of stops) off();
    stops = [];
  };

  registry.add(() => {
    invalidate();
    useStore.setState({ data: undefined, error: undefined, refreshing: false, updatedAt: undefined });
  });

  return {
    useStore,
    retain() {
      holders += 1;
      if (holders === 1) start();
      let released = false;
      return () => {
        if (released) return;
        released = true;
        holders -= 1;
        if (holders === 0) stop();
      };
    },
    async refresh() {
      clearTimeout(timer);
      useStore.setState({ refreshing: true });
      try {
        await read();
      } finally {
        useStore.setState({ refreshing: false });
      }
    },
    outdate: () => schedule(),
    pending(maxWait) {
      const bounded = (done: Promise<void> | undefined) =>
        Promise.race([
          done,
          // Une échéance, pas une minuterie de relecture : rien n’est à défaire.
          new Promise((resolve) => AbortSignal.timeout(maxWait).addEventListener("abort", resolve)),
        ]);
      const moved = forgetIfMoved();
      if (timer === undefined && !again && !moved) {
        if (reading) return bounded(latest);
        if (useStore.getState().data !== undefined) return undefined;
      }
      clearTimeout(timer);
      timer = undefined;
      waitingSince = undefined;
      again = false;
      return bounded(read());
    },
    patch(update) {
      const before = useStore.getState().data;
      if (before === undefined) return () => undefined;
      const after = update(before);
      useStore.setState({ data: after });
      return () => {
        if (useStore.getState().data === after) useStore.setState({ data: before });
      };
    },
    set(data) {
      // Une lecture partie avant ne remplace pas cette valeur ; un événement reçu pendant elle relira quand même.
      applied = ++request;
      useStore.setState({ data, error: undefined, updatedAt: Date.now() });
    },
  };
}

/** Garde un store abonné tant que le composant est monté. */
export function useRetain(...stores: Array<Pick<DomainStore<unknown>, "retain"> | undefined>) {
  useEffect(() => {
    const releases = stores.map((store) => store?.retain());
    return () => {
      for (const release of releases) release?.();
    };
    // biome-ignore lint/correctness/useExhaustiveDependencies: les stores sont stables ; on suit leur identité.
  }, stores);
}

/** Famille de stores, un par clé (un module, un filtre du journal) ; créés à la demande, gardés ensuite. */
export function storeFamily<K extends string, T>(make: (key: K) => DomainStore<T>): (key: K) => DomainStore<T> {
  const stores = new Map<K, DomainStore<T>>();
  return (key) => {
    let store = stores.get(key);
    if (!store) {
      store = make(key);
      stores.set(key, store);
    }
    return store;
  };
}

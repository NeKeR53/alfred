/**
 * Store d’un domaine (automatisations, états, tâches de fond, scripts gardés, journal…) : la seule couche qui appelle
 * `invoke` pour lire ce domaine et qui écoute ses événements (docs/refonte-reglages.md, 2.6). Les composants lisent
 * des sélecteurs.
 *
 * - Lecture à la première abonnée, puis à chaque événement du domaine, **regroupés** : une seule relecture une fois
 *   au calme (250 ms), comme le Journal le faisait déjà.
 * - Une action **ne relit pas** : elle applique sa mise à jour optimiste (`patch`), appelle le cœur, et attend
 *   l’événement qu’il émet. En cas d’échec, elle revient en arrière (la fonction rendue par `patch`).
 * - La dernière valeur connue reste en mémoire : une page rouverte s’affiche tout de suite, puis se relit (UI
 *   d’abord). Elle appartient à un espace de travail : un autre espace ouvert, elle est oubliée.
 */
import { useEffect } from "react";
import { create, type StoreApi, type UseBoundStore } from "zustand";
import { onNativeEvent } from "../lib/native";
import { useShell } from "./store";

/** Délai de regroupement des événements, en millisecondes. */
export const GROUP_DELAY = 250;

export interface DomainState<T> {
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
  /** Hook zustand : `store.use((state) => state.data)`. */
  use: UseBoundStore<StoreApi<DomainState<T>>>;
  /** S’abonne : lit si besoin, puis écoute les événements. Rend la fonction de désabonnement. */
  retain: () => () => void;
  /** Relecture demandée (« Actualiser », « Réessayer ») : `refreshing` tant qu’elle dure. */
  refresh: () => Promise<void>;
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

const errorText = (failure: unknown) => (failure instanceof Error ? failure.message : String(failure));
const currentSpace = () => useShell.getState().snapshot?.path ?? "";

export function createDomainStore<T>(options: DomainOptions<T>): DomainStore<T> {
  const use = create<DomainState<T>>(() => ({
    data: undefined,
    error: undefined,
    refreshing: false,
    updatedAt: undefined,
  }));
  let holders = 0;
  let stops: Array<() => void> = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  let request = 0;
  let space = currentSpace();

  const read = async () => {
    const current = ++request;
    try {
      const next = await options.read();
      if (current !== request) return;
      const previous = use.getState().data;
      use.setState({ data: next, error: undefined, updatedAt: Date.now() });
      options.onRead?.(next, previous);
    } catch (failure) {
      if (current !== request) return;
      use.setState({ error: errorText(failure) });
    }
  };

  const schedule = () => {
    clearTimeout(timer);
    timer = setTimeout(() => void read(), options.delay ?? GROUP_DELAY);
  };

  /** Un autre espace de travail : la valeur gardée ne vaut plus. */
  const forgetIfMoved = () => {
    const now = currentSpace();
    if (now === space) return false;
    space = now;
    request++;
    use.setState({ data: undefined, error: undefined, updatedAt: undefined });
    return true;
  };

  const start = () => {
    forgetIfMoved();
    void read();
    stops = options.events.map((event) =>
      onNativeEvent(event, (payload) => {
        if (!options.accept || options.accept(event, payload)) schedule();
      }),
    );
    stops.push(
      useShell.subscribe((state, before) => {
        if (state.snapshot?.path !== before.snapshot?.path && forgetIfMoved()) void read();
      }),
    );
  };

  const stop = () => {
    clearTimeout(timer);
    timer = undefined;
    for (const off of stops) off();
    stops = [];
  };

  registry.add(() => {
    request++;
    use.setState({ data: undefined, error: undefined, refreshing: false, updatedAt: undefined });
  });

  return {
    use,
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
      use.setState({ refreshing: true });
      try {
        await read();
      } finally {
        use.setState({ refreshing: false });
      }
    },
    patch(update) {
      const before = use.getState().data;
      if (before === undefined) return () => undefined;
      const after = update(before);
      use.setState({ data: after });
      return () => {
        if (use.getState().data === after) use.setState({ data: before });
      };
    },
    set(data) {
      request++;
      use.setState({ data, error: undefined, updatedAt: Date.now() });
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

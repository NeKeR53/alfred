import { useState, useSyncExternalStore } from "react";
import { useShell } from "./store";

/**
 * Dernière valeur connue d’une rubrique d’Alfred (Réglages, marketplace, listes du cœur), gardée le temps du
 * lancement et par espace de travail. Rouverte, la rubrique s’affiche tout de suite avec elle, sans « Chargement… » ;
 * sa relecture se fait en arrière-plan et remplace la valeur à son arrivée. C’est la règle des pages (`useAlfredState`,
 * SDK.md, section 3, « L’interface d’abord ») appliquée aux pages d’Alfred.
 *
 * S’emploie comme `useState` : `const [entries, setEntries] = useLastKnown<VaultEntry[] | undefined>("coffre", undefined)`.
 */
const known = new Map<string, unknown>();
/** Rubriques affichées : une valeur écrite les redessine. */
const listeners = new Set<() => void>();

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function write(slot: string, value: unknown) {
  known.set(slot, value);
  for (const listener of listeners) listener();
}

export function useLastKnown<T>(key: string, initial: T): [T, (next: T | ((current: T) => T)) => void] {
  const space = useShell((state) => state.snapshot?.path ?? "");
  const slot = `${space}\u0000${key}`;
  const [first] = useState(() => initial);
  // La valeur se lit toujours à sa place : un autre espace ouvert, l’écran encore affiché ne montre pas l’ancien.
  // `useSyncExternalStore` la relit à chaque affichage : la carte `known` change hors de React.
  const read = () => (known.has(slot) ? (known.get(slot) as T) : first);
  const value = useSyncExternalStore(subscribe, read);
  const set = (next: T | ((current: T) => T)) => {
    const current = known.has(slot) ? (known.get(slot) as T) : first;
    write(slot, typeof next === "function" ? (next as (current: T) => T)(current) : next);
  };
  return [value, set];
}

/** Oublie tout (tests, espace fermé). */
export function forgetLastKnown() {
  known.clear();
}

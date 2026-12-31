/** SDK : états partagés d’un module. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useReread } from "./async";
import { AlfredSdkError, onShellEvent, request } from "./bridge";
import { shell } from "./page";

// --- États partagés --------------------------------------------------------------------------------------------

export interface AlfredStateOptions<Value, Selected> {
  /**
   * Paramètres de l’état (`useAlfredState("jira/tickets-du-filtre", { params: { jql } })`) : deux abonnés avec les
   * mêmes paramètres partagent le même état, et le fournisseur ne le rafraîchit qu’une fois.
   */
  params?: Record<string, unknown> | null;
  /** Identifiant d’une entité (`jira/ticket`), ou valeur du seul paramètre d’un état. */
  key?: string | number | null;
  /** Compte visé ; omis : celui de la page pour ce besoin, sinon celui par défaut. */
  instance?: string | null;
  /**
   * Partie de la valeur que la page montre (`(boite) => boite.filter((m) => !m.lu).length`). La page ne se redessine
   * que si cette partie change (comparaison structurelle).
   */
  select?: (value: Value) => Selected;
}

export interface AlfredState<Selected> {
  /**
   * Valeur courante (la partie choisie par `select`) ; `undefined` tant que l’état est vide. La dernière valeur
   * connue arrive tout de suite, même après un redémarrage d’Alfred : elle est gardée sur le disque.
   */
  data: Selected | undefined;
  /**
   * Aucune valeur encore, jamais : la toute première lecture est en cours. Faux dès qu’une valeur est connue, même
   * ancienne. Ne remplace jamais toute la page : seul le bloc qui montre cette donnée attend.
   */
  loading: boolean;
  /**
   * Une lecture est en cours (`refresh`, valeur périmée relue en arrière-plan) ; `data` reste affichée. À passer à
   * `isLoading` de `ListPage`, `Table` ou `Drawer` : avec des lignes, une barre fine en haut de la liste.
   */
  refreshing: boolean;
  /** La dernière lecture a échoué ; la valeur précédente reste dans `data`. */
  error: Error | undefined;
  /** Dernier changement de la valeur. */
  updatedAt: Date | undefined;
  /** Dernière lecture réussie chez le service : l’âge de la valeur. */
  checkedAt: Date | undefined;
  /** Dernier rafraîchissement par le fournisseur : heure, erreur, prochain passage. */
  status: { lastRunAt?: Date; lastError?: string; nextAt?: Date; failures: number } | undefined;
  /**
   * Demande au fournisseur de relire l’état maintenant, même frais : une seule lecture pour toutes les pages
   * abonnées, qui suivent. La promesse se résout quand la lecture est finie : passée à `onPress` d’une `Action`
   * « Actualiser », le bouton montre son attente.
   */
  refresh: () => Promise<void>;
}

interface SharedStatePush {
  data?: unknown;
  error?: { message: string };
  loading: boolean;
  refreshing: boolean;
  updatedAt?: number;
  checkedAt?: number;
  status?: { lastRunAt?: number | null; lastError?: string | null; nextAt?: number | null; failures?: number };
}

/** Égalité structurelle : mêmes valeurs, mêmes champs, quel que soit leur ordre. */
export function sameValue(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a) && Array.isArray(b))
    return a.length === b.length && a.every((item, index) => sameValue(item, b[index]));
  const left = Object.keys(a as Record<string, unknown>).filter(
    (key) => (a as Record<string, unknown>)[key] !== undefined,
  );
  const right = Object.keys(b as Record<string, unknown>).filter(
    (key) => (b as Record<string, unknown>)[key] !== undefined,
  );
  return (
    left.length === right.length &&
    left.every((key) => sameValue((a as Record<string, unknown>)[key], (b as Record<string, unknown>)[key]))
  );
}

/** JSON aux clés triées : deux objets de mêmes valeurs donnent la même chaîne. */
function stableInput(value: unknown): string {
  if (value === undefined || value === null || typeof value !== "object") return JSON.stringify(value ?? null);
  if (Array.isArray(value)) return `[${value.map(stableInput).join(",")}]`;
  return `{${Object.entries(value as Record<string, unknown>)
    .filter(([, field]) => field !== undefined)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([name, field]) => `${JSON.stringify(name)}:${stableInput(field)}`)
    .join(",")}}`;
}

let stateSequence = 0;

/**
 * S’abonne à un état partagé d’Alfred : la seule source de vérité d’une donnée d’un service. La page reçoit la valeur
 * courante tout de suite (la dernière connue, gardée sur le disque, même après un redémarrage), puis chaque
 * changement, d’où qu’il vienne (une autre page, une fonction, une automatisation, une autre fenêtre) ; aucune
 * requête ne part pour cela. Une liste d’entités (`jira/mes-tickets`) arrive avec ses objets, chacun rangé une seule
 * fois : relire un ticket met à jour toutes les listes qui le montrent. À l’ouverture et au retour sur la page, Alfred
 * relit l’état en arrière-plan seulement s’il est vide ou plus vieux que son âge maximal (`maxAge` du fournisseur,
 * réglable dans la page Activité). `name` à `null` : rien n’est suivi.
 *
 * ```tsx
 * const nonLus = useAlfredState<Mail[], number>("mail/boite-de-reception", {
 *   select: (boite) => boite.filter((mail) => !mail.lu).length,
 * });
 * ```
 */
export function useAlfredState<Value = unknown, Selected = Value>(
  name: string | null | undefined,
  options: AlfredStateOptions<Value, Selected> = {},
): AlfredState<Selected> {
  const key = options.key === null || options.key === undefined ? undefined : String(options.key);
  const instance = options.instance ?? undefined;
  const paramsKey = options.params ? stableInput(options.params) : "";
  const select = useRef(options.select);
  select.current = options.select;
  const id = `${name ?? ""}|${key ?? ""}|${instance ?? ""}|${paramsKey}`;
  const [view, setView] = useState<{ id: string; data?: Selected; push: SharedStatePush }>({
    id,
    push: { loading: Boolean(name), refreshing: false },
  });
  const shown = useRef(view);
  const watch = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (!name) {
      shown.current = { id, push: { loading: false, refreshing: false } };
      setView(shown.current);
      return;
    }
    stateSequence += 1;
    const current = `e${stateSequence}`;
    watch.current = current;
    const stop = onShellEvent("state", (payload) => {
      const message = payload as { watch?: string; state?: SharedStatePush } | null;
      if (message?.watch !== current || !message.state) return;
      const push = message.state;
      const choose = select.current;
      const data = (push.data === undefined || !choose ? push.data : choose(push.data as Value)) as
        | Selected
        | undefined;
      // La page ne se redessine que si ce qu’elle montre change : sa partie de la valeur, son chargement, son erreur.
      // La comparaison se fait avant `setView` : React n’est pas même appelé quand rien ne change.
      const previous = shown.current;
      const same =
        previous.id === id &&
        sameValue(previous.data, data) &&
        previous.push.loading === push.loading &&
        previous.push.error?.message === push.error?.message &&
        (choose !== undefined || previous.push.refreshing === push.refreshing);
      if (same) return;
      shown.current = { id, data, push };
      setView(shown.current);
    });
    const params = paramsKey ? (JSON.parse(paramsKey) as Record<string, unknown>) : undefined;
    request("states.watch", {
      watch: current,
      name,
      ...(key ? { key } : {}),
      ...(instance ? { instance } : {}),
      ...(params ? { params } : {}),
    }).catch((error: unknown) => {
      shown.current = {
        id,
        push: {
          loading: false,
          refreshing: false,
          error: { message: error instanceof Error ? error.message : String(error) },
        },
      };
      setView(shown.current);
    });
    return () => {
      stop();
      if (watch.current === current) watch.current = undefined;
      void request("states.unwatch", { watch: current }).catch(() => undefined);
    };
  }, [id, name, key, instance, paramsKey]);
  const refresh = useCallback(async () => {
    if (watch.current) await request("states.refresh", { watch: watch.current }).catch(() => undefined);
  }, []);
  useReread(refresh);
  const current = view.id === id ? view : { id, data: undefined, push: { loading: Boolean(name), refreshing: false } };
  const errorMessage = current.push.error?.message;
  const error = useMemo(() => (errorMessage ? new AlfredSdkError(errorMessage) : undefined), [errorMessage]);
  return {
    data: current.data,
    loading: current.push.loading,
    refreshing: current.push.refreshing,
    error,
    updatedAt: current.push.updatedAt !== undefined ? new Date(current.push.updatedAt) : undefined,
    checkedAt: current.push.checkedAt !== undefined ? new Date(current.push.checkedAt) : undefined,
    status: current.push.status
      ? {
          ...(current.push.status.lastRunAt ? { lastRunAt: new Date(current.push.status.lastRunAt) } : {}),
          ...(current.push.status.lastError ? { lastError: current.push.status.lastError } : {}),
          ...(current.push.status.nextAt ? { nextAt: new Date(current.push.status.nextAt) } : {}),
          failures: current.push.status.failures ?? 0,
        }
      : undefined,
    refresh,
  };
}

type StateTarget = { params?: Record<string, unknown>; key?: string | number; instance?: string };

/**
 * États partagés hors d’un composant (fonctions, et pages pour un geste) : lire une fois, s’abonner pour un temps,
 * publier (module déclarant seulement).
 */
export const states = {
  /** Valeur courante : `{ value, empty, updatedAt, refresh }` ; une liste d’entités rend ses objets. */
  get<Value = unknown>(
    name: string,
    options: StateTarget = {},
  ): Promise<{ value: Value | null; empty: boolean; updatedAt?: number | null; refresh?: unknown }> {
    return request("states.get", { name, ...options });
  },
  /**
   * Abonne la fonction à un état pour `seconds` secondes (10 minutes par défaut, un jour au plus) : le fournisseur
   * le rafraîchit pendant ce temps. Les changements arrivent par le bus d’événements (`events.subscribes` sur
   * `module/etat.<id>`). Rend `{ id }`, pour `states.unsubscribe(id)`.
   */
  subscribe(name: string, options: StateTarget & { seconds?: number } = {}) {
    return request<{ id: string; key: string }>("states.subscribe", { name, ...options });
  },
  unsubscribe(id: string) {
    return request<{ removed: boolean }>("states.unsubscribe", { id });
  },
  /** Publie un état ou une entité du module : chaque abonné se met à jour. */
  publish(name: string, value: unknown, options: StateTarget = {}) {
    return request<{ changed: number }>("states.publish", { name, value, ...options });
  },
};

// --- Entre la page et son panneau ------------------------------------------------------------------------------

const CHANGED = { alfred: "changed" } as const;

export function isChangeMessage(message: unknown) {
  return typeof message === "object" && message !== null && (message as { alfred?: unknown }).alfred === "changed";
}

/**
 * Prévient l’autre cadre de la page qu’une donnée a changé (après une écriture dans le panneau, ou dans la liste) :
 * chaque `useAsync` de l’autre cadre se relance de lui-même.
 */
export function announceChange() {
  return shell.send(CHANGED).catch(() => undefined);
}

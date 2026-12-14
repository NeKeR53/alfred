/**
 * Conversation de page choisie dans le menu de gauche, à montrer par la page : son cadre la reçoit en action
 * d’emplacement (`agentSlotAction` avec `open` et `document`), dès qu’il est affiché et a déclaré un emplacement.
 * La demande attend l’ouverture de la page, puis s’oublie : une page ouverte bien plus tard ne la rejoue pas.
 */
export interface PageReveal {
  conversation: string;
  document?: string;
}

/** Durée pendant laquelle une demande attend que la page s’affiche. */
const KEPT_MS = 15_000;

const pending = new Map<string, PageReveal & { at: number }>();
const listeners = new Map<string, Set<() => void>>();

/** Demande à la page `page` de montrer la conversation, et prévient ses cadres déjà affichés. */
export function revealInPage(page: string, reveal: PageReveal) {
  pending.set(page, { ...reveal, at: Date.now() });
  for (const signal of listeners.get(page) ?? []) signal();
}

/** Demande en attente pour la page, rendue une fois. */
export function takeReveal(page: string): PageReveal | undefined {
  const reveal = pending.get(page);
  pending.delete(page);
  if (!reveal || Date.now() - reveal.at > KEPT_MS) return undefined;
  const { at: _at, ...rest } = reveal;
  return rest;
}

/** Une demande est en attente pour la page (sans la prendre). */
export const hasReveal = (page: string) => pending.has(page);

/** Le cadre de la page est prévenu des demandes faites tant qu’il est affiché. */
export function onReveal(page: string, signal: () => void): () => void {
  const set = listeners.get(page) ?? new Set();
  set.add(signal);
  listeners.set(page, set);
  return () => {
    set.delete(signal);
  };
}

/**
 * Journal de l’aiguilleur dans le fil d’Alfred (AP-91, `learned/journal.rs`) : pour chaque demande de la pastille, ce
 * que l’aiguilleur a proposé, ce qu’Alfred a choisi, et la correction s’il y en a une.
 *
 * Chemin de chargement : le fil d’Alfred s’affiche sans attendre ; le journal se lit à part, en une commande groupée
 * (`learned.journal`), à la première abonnée, puis à chaque `learned:journal` (une demande) et `learned:changed`
 * (l’avancement du modèle). Une lecture en panne garde les dernières lignes. Tant que rien n’est lu, une demande
 * confiée seule reste montrée par sa trace « Alfred → Mails » (`traces.ts`).
 */
import { useEffect } from "react";
import { invoke } from "../../lib/native";
import { createDomainStore, type DomainStore } from "../../shell/domainStore";
import type { Turn } from "../agent/model";
import type { LearnedModel } from "../aiModels/api";

interface Named {
  id: string;
  name: string;
}

export interface Routing {
  id: string;
  /** Heure de la demande, en millisecondes. */
  at: number;
  text: string;
  status: "solo" | "alfred" | "doubt" | "training" | "missing" | "downloading" | "cold" | "slow" | "failed" | "gesture";
  /** Un geste que Laya a compris et fait devant une question, sans tour d’agent ; l’agent est celui qui demandait. */
  gesture?: { id: string; agent: Named | null } | null;
  /** La suite de l’échange avec celui qui la reçoit (« et l’autre ? »). */
  follows?: boolean;
  /** Ce que l’aiguilleur a proposé, même arrivé après le délai de la pastille. */
  proposed: Named | null;
  confidence: number | null;
  error: string | null;
  /** Exemples appris et minimum pour confier seul, pendant l’entraînement. */
  examples: number | null;
  minExamples: number | null;
  /** Le choix final ; `null` tant qu’Alfred n’a pas fini. */
  choice: string | null;
  /** Les agents choisis par Alfred ; vide s’il a traité la demande lui-même. */
  chosen: Named[];
  example: "kept" | "learned" | null;
  weight: number | null;
  same: boolean | null;
  /** L’agent a dit que la demande n’était pas pour lui ; pour un geste, l’utilisateur l’a repris. */
  refused: boolean;
  correction: { by: Named; to: Named[]; at: number } | null;
  /** Le tour de la demande dans le fil d’Alfred ; absent d’une demande confiée seule. */
  turn: string | null;
  /** La trace « Alfred → Mails » d’une demande confiée seule. */
  trace: string | null;
  /** « Même choix qu’Alfred », au moment de la décision. */
  rate: { same: number; of: number };
  solo: { count: number; corrected: number };
}

interface RoutingJournal {
  entries: Routing[];
  model: Pick<LearnedModel, "status" | "received" | "total">;
}

const NO_ROUTING: Routing[] = [];

/** Garde les objets inchangés d’une lecture à l’autre : seule la ligne qui change se redessine. */
function keepSame(next: Routing[], previous: Routing[] | undefined): Routing[] {
  if (!previous) return next;
  const known = new Map(previous.map((entry) => [entry.id, entry]));
  const kept = next.map((entry) => {
    const before = known.get(entry.id);
    return before && JSON.stringify(before) === JSON.stringify(entry) ? before : entry;
  });
  return kept.length === previous.length && kept.every((entry, index) => entry === previous[index]) ? previous : kept;
}

export const routingStore: DomainStore<RoutingJournal> = createDomainStore<RoutingJournal>({
  name: "learned.journal",
  read: async (): Promise<RoutingJournal> => {
    const read = await invoke<RoutingJournal>("learned.journal", { limit: 100 });
    return { ...read, entries: keepSame(read.entries, routingStore.useStore.getState().data?.entries) };
  },
  events: ["learned:journal", "learned:changed"],
});

/** Les demandes aiguillées du fil d’Alfred ; rien n’est lu tant que `enabled` est faux (une autre conversation). */
export function useAlfredRouting(enabled: boolean): Routing[] {
  useEffect(() => (enabled ? routingStore.retain() : undefined), [enabled]);
  const entries = routingStore.useStore((state) => (state.data?.entries.length ? state.data.entries : NO_ROUTING));
  return enabled ? entries : NO_ROUTING;
}

/** Ce qui n’a pas de tour dans le fil d’Alfred : une demande partie seule chez un agent, ou un geste. */
const isAlone = (entry: Routing) => entry.status === "solo" || entry.status === "gesture";

/**
 * Où va chaque ligne : sous le tour de sa demande, dès qu’Alfred l’a (`byTurn`), ou, sans tour d’Alfred, à son
 * heure avec les mots de l’utilisateur (`alone`), à la place de sa trace (`traces`).
 */
export function placeRouting(turns: readonly Pick<Turn, "id">[], entries: readonly Routing[]) {
  const shown = new Set(turns.map(({ id }) => id));
  const byTurn = new Map<string, Routing>();
  const alone: Routing[] = [];
  const traces = new Set<string>();
  for (const entry of entries) {
    if (entry.trace) traces.add(entry.trace);
    if (entry.turn && shown.has(entry.turn)) byTurn.set(entry.turn, entry);
    else if (isAlone(entry)) alone.push(entry);
  }
  return { byTurn, alone, traces };
}

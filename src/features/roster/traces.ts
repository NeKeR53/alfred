/**
 * Traces des échanges entre agents (AP-16, `agent_traces.rs`) : chaque question, information ou réponse entre agents,
 * chaque demande de mission, chaque compte rendu de mission et chaque phrase dite à voix haute (AP-66) laisse une ligne
 * dans le fil d’Alfred. Une trace
 * ne réveille pas Alfred : elle n’est pas un message de sa conversation, elle s’affiche entre ses tours.
 *
 * Chemin de chargement : le fil d’Alfred s’affiche sans attendre ; les traces se lisent à part (`roster.traces`), à la
 * première abonnée, puis à chaque `roster:trace`. Une lecture en panne garde les dernières traces lues : le fil n’en
 * perd rien et ne se vide pas.
 */
import { useEffect } from "react";
import { invoke } from "../../lib/native";
import { createDomainStore } from "../../shell/domainStore";
import type { Turn } from "../agent/model";

export type TraceKind =
  | "question"
  | "information"
  | "answer"
  | "missionRequest"
  | "missionReport"
  | "mission"
  /** Phrase dite à voix haute à l’utilisateur (AP-66). */
  | "spoken";

export interface AgentTrace {
  id: string;
  /** Heure, en millisecondes. */
  at: number;
  kind: TraceKind;
  from: string;
  fromName: string;
  to: string;
  toName: string;
  text: string;
  /** Ce qui l’a déclenchée : « Automatisation « Relevé des mails » », « Page « Ventes » », « Notification ». */
  source?: string | null;
}

const NO_TRACES: AgentTrace[] = [];

export const tracesStore = createDomainStore<AgentTrace[]>({
  name: "roster.traces",
  read: async () => (await invoke<AgentTrace[] | null>("roster.traces", { limit: 100 })) ?? [],
  events: ["roster:trace"],
});

/** Les traces du fil d’Alfred ; rien n’est lu tant que `enabled` est faux (une autre conversation). */
export function useAlfredTraces(enabled: boolean): AgentTrace[] {
  useEffect(() => (enabled ? tracesStore.retain() : undefined), [enabled]);
  // Aucune trace : toujours la même liste vide, pour qu’une première lecture vide ne redessine pas le fil.
  const traces = tracesStore.useStore((state) => (state.data?.length ? state.data : NO_TRACES));
  return enabled ? traces : NO_TRACES;
}

/**
 * Range les traces entre les tours, par l’heure : `before` celles d’avant le premier tour, puis, par tour, celles
 * venues après son début et avant le tour suivant.
 */
export function placeTraces<T extends { at: number }>(
  turns: readonly Pick<Turn, "id" | "startedAt">[],
  traces: readonly T[],
): { before: T[]; after: Map<string, T[]> } {
  const before: T[] = [];
  const after = new Map<string, T[]>();
  for (const trace of traces) {
    let owner: string | undefined;
    for (const turn of turns) {
      if (turn.startedAt <= trace.at) owner = turn.id;
      else break;
    }
    if (!owner) before.push(trace);
    else after.set(owner, [...(after.get(owner) ?? []), trace]);
  }
  return { before, after };
}

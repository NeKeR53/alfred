/**
 * Traces des échanges entre agents (AP-16, `agent_traces.rs`) : chaque question, information ou réponse entre agents,
 * chaque demande de mission et chaque compte rendu de mission laisse une ligne dans le fil d’Alfred. Une question posée
 * à l’utilisateur et une phrase dite écrite nulle part s’y lisent comme des messages (AP-159) ; un autre fil montre ses
 * questions. Une trace ne réveille pas Alfred : elle n’est pas un message de sa conversation, elle s’affiche entre ses
 * tours.
 *
 * Chemin de chargement : le fil s’affiche sans attendre ; les traces se lisent à part (`roster.traces`), à la
 * première abonnée, puis à chaque `roster:trace`. Une lecture en panne garde les dernières traces lues : le fil n’en
 * perd rien et ne se vide pas.
 */
import { useEffect } from "react";
import { useStore } from "zustand";
import { invoke } from "../../lib/native";
import { createDomainStore, storeFamily } from "../../shell/domainStore";
import type { Turn } from "../agent/model";

export type TraceKind =
  | "question"
  | "information"
  | "answer"
  | "missionRequest"
  | "missionReport"
  | "mission"
  /** Phrase dite à voix haute, écrite nulle part ailleurs (AP-66, AP-159). */
  | "spoken"
  /** Question posée à l’utilisateur (AP-159). */
  | "asked";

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
  /** La conversation où la question attend sa réponse. */
  conversation?: string | null;
  /** La question telle que la voix l’a dite. */
  say?: string | null;
}

const NO_TRACES: AgentTrace[] = [];

const tracesFamily = storeFamily((conversation: string) =>
  createDomainStore<AgentTrace[]>({
    name: conversation ? `roster.traces:${conversation}` : "roster.traces",
    read: async () =>
      (await invoke<AgentTrace[] | null>("roster.traces", {
        limit: 100,
        ...(conversation ? { conversation } : {}),
      })) ?? [],
    events: ["roster:trace"],
  }),
);

/** Les traces du fil d’Alfred. */
export const tracesStore = tracesFamily("");

function useStoredTraces(key: string | undefined): AgentTrace[] {
  const store = tracesFamily(key ?? "");
  const enabled = key !== undefined;
  useEffect(() => (enabled ? store.retain() : undefined), [store, enabled]);
  // Aucune trace : toujours la même liste vide, pour qu’une première lecture vide ne redessine pas le fil.
  const traces = useStore(store.useStore, (state) => (state.data?.length ? state.data : NO_TRACES));
  return enabled ? traces : NO_TRACES;
}

/** Les traces du fil d’Alfred ; rien n’est lu tant que `enabled` est faux (une autre conversation). */
export const useAlfredTraces = (enabled: boolean): AgentTrace[] => useStoredTraces(enabled ? "" : undefined);

/** Ce qui se range dans ce fil : tout pour celui d’Alfred, ailleurs les questions de la conversation. */
export const useThreadTraces = (conversation: string | undefined, alfred: boolean): AgentTrace[] =>
  useStoredTraces(alfred ? "" : conversation);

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

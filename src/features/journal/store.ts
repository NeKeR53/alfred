/**
 * Store du journal : les exécutions passées (`journal.list`, filtré par source, sujet ou module) et les dernières
 * durées de chaque élément qui tourne seul (`journal.recentRuns`, une lecture pour toutes les courbes). Les
 * exécutions arrivent en rafale : une seule relecture une fois au calme.
 */
import { invoke } from "../../lib/native";
import { createDomainStore, storeFamily } from "../../shell/domainStore";
import type { JournalEntry } from "./lines";

export interface JournalFilter {
  /** Source : `automation`, `schedule`, `job`, `sync`… ; absente, toutes. */
  kind?: string;
  /** Un élément précis : l’id d’une automatisation, « module/id » d’une planification. */
  subject?: string;
  /** Les sujets d’un module (« module/… »). */
  module?: string;
}

/** Nombre d’exécutions lues pour l’Historique. */
export const JOURNAL_LIMIT = 500;

const keyOf = (filter: JournalFilter) => JSON.stringify([filter.kind ?? "", filter.subject ?? "", filter.module ?? ""]);

const family = storeFamily((key: string) => {
  const [kind, subject, module] = JSON.parse(key) as [string, string, string];
  return createDomainStore<JournalEntry[]>({
    name: `journal ${key}`,
    read: async () =>
      (await invoke<JournalEntry[]>("journal.list", {
        ...(kind ? { kind } : {}),
        ...(subject ? { subject } : {}),
        ...(module ? { module } : {}),
        limit: JOURNAL_LIMIT,
      })) ?? [],
    events: ["journal:changed"],
  });
});

export const journalStore = (filter: JournalFilter = {}) => family(keyOf(filter));

/** Par « source:sujet », les dernières exécutions, la plus ancienne d’abord. */
export type RecentRuns = Record<string, Array<{ at: string; ok: boolean; durationMs: number | null }>>;

export const runsStore = createDomainStore<RecentRuns>({
  name: "dernières exécutions",
  read: async () => (await invoke<RecentRuns>("journal.recentRuns", { per: 12 })) ?? {},
  events: ["journal:changed"],
});

/** Contrat de `journal` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export { formatDuration, JOURNAL_KINDS, type JournalEntry, journalLines } from "./lines";
export { type JournalFilter, journalStore, type RecentRuns, runsStore } from "./store";

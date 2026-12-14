/**
 * Le journal d’exécution en lignes : ce qu’Alfred a exécuté pour l’espace (fonctions, webhooks, clients, IA,
 * planifications, automatisations, tâches de fond, partages, agents). Chaque exécution est une ligne de résumé, son
 * détail technique suit en retrait. Lu par l’Historique de la page Activité (`LogViewer`).
 */
import type { LogLine } from "socle-ui";
import { messages } from "../../i18n";
import { localNumber } from "../../i18n/format";

export interface JournalEntry {
  id: number;
  /** Horodatage ISO (UTC). */
  at: string;
  kind: string;
  /** Ce qui a été exécuté : `module/fonction`, identifiant du client… */
  subject: string;
  /** `ok` ou `error`. */
  status: string;
  durationMs: number | null;
  summary: string;
  detail: unknown;
}

/** Sources du journal, pour le filtre de l’Historique (page Activité) ; libellés dans `journal.kinds`. */
export const JOURNAL_KINDS = [
  "all",
  "function",
  "webhook",
  "client",
  "ai",
  "schedule",
  "automation",
  "job",
  "sync",
  "python",
  "cli",
  "git",
  "module",
  "event",
  "command",
  "agent",
  "log",
] as const;

export type KindFilter = (typeof JOURNAL_KINDS)[number];

/** Libellé d’une ligne : au singulier, pour la colonne Type. */
function kindLabel(kind: string): string {
  const labels: Record<string, string> = messages().journal.kind;
  return labels[kind] ?? kind;
}

const numberFormat = localNumber({ maximumFractionDigits: 1 });

export function formatDuration(ms: number | null): string {
  if (ms === null || ms === undefined) return "—";
  if (ms < 1000) return `${numberFormat.format(ms)} ms`;
  if (ms < 60_000) return `${numberFormat.format(ms / 1000)} s`;
  return `${numberFormat.format(ms / 60_000)} min`;
}

export const isFailure = (entry: JournalEntry) => entry.status !== "ok";

function detailText(detail: unknown): string {
  if (typeof detail === "string") return detail;
  return JSON.stringify(detail, null, 2);
}

/** Une exécution en lignes du journal : une ligne de résumé, puis son détail technique, en retrait. */
export function journalLines(entries: JournalEntry[]): LogLine[] {
  // Le journal se lit du plus ancien au plus récent ; le backend rend le plus récent d’abord.
  const t = messages().journal;
  return [...entries].reverse().flatMap((entry) => {
    const level = isFailure(entry) ? ("error" as const) : ("info" as const);
    const head = [
      kindLabel(entry.kind),
      entry.subject,
      isFailure(entry) ? t.failed : t.succeeded,
      formatDuration(entry.durationMs),
      entry.summary || "—",
    ].join(" · ");
    const hasDetail = entry.detail !== null && entry.detail !== undefined;
    const detail = hasDetail ? detailText(entry.detail).split("\n") : [];
    return [
      { text: head, time: entry.at, level },
      ...detail.map((line) => ({ text: `    ${line}`, time: entry.at, level })),
    ];
  });
}

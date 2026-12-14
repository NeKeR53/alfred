/**
 * Le journal d’exécution en lignes : ce qu’Alfred a exécuté pour l’espace (fonctions, webhooks, clients, IA,
 * planifications, automatisations, tâches de fond, partages, agents). Chaque exécution est une ligne de résumé, son
 * détail technique suit en retrait. Lu par l’Historique de la page Activité (`LogViewer`).
 */
import type { LogLine } from "socle-ui";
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

/** Sources du journal, pour le filtre de l’Historique (page Activité). */
export const JOURNAL_KINDS = [
  { value: "all", label: "Toutes les sources" },
  { value: "function", label: "Fonctions" },
  { value: "webhook", label: "Webhooks" },
  { value: "client", label: "Clients" },
  { value: "ai", label: "IA" },
  { value: "schedule", label: "Planification" },
  { value: "automation", label: "Automatisations" },
  { value: "job", label: "Tâches de fond" },
  { value: "sync", label: "Partage en équipe" },
  { value: "python", label: "Python" },
  { value: "git", label: "Git" },
  { value: "module", label: "Modules" },
  { value: "event", label: "Événements" },
  { value: "command", label: "Commandes" },
  { value: "agent", label: "Agents" },
  { value: "log", label: "Messages" },
] as const;

export type KindFilter = (typeof JOURNAL_KINDS)[number]["value"];

/** Libellé d’une ligne : au singulier, pour la colonne Type. */
const KIND_LABEL: Record<string, string> = {
  function: "Fonction",
  webhook: "Webhook",
  client: "Client",
  ai: "IA",
  schedule: "Planification",
  automation: "Automatisation",
  job: "Tâche de fond",
  event: "Événement",
  command: "Commande",
  agent: "Agent",
  module: "Module",
  sync: "Partage",
  python: "Python",
  git: "Git",
  log: "Message",
};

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
  return [...entries].reverse().flatMap((entry) => {
    const level = isFailure(entry) ? ("error" as const) : ("info" as const);
    const head = [
      KIND_LABEL[entry.kind] ?? entry.kind,
      entry.subject,
      isFailure(entry) ? "Échec" : "Réussi",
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

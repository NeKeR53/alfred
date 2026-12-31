/** Commandes `schedules.*` du backend (voir `src-tauri/src/functions/schedules.rs`). */
export interface ScheduleItem {
  module: string;
  id: string;
  description: string;
  function: string;
  everyMinutes: number | null;
  /** Relevé rapproché : intervalle en secondes (au moins 5). */
  everySeconds?: number | null;
  at: string | null;
  enabled: boolean;
  running?: boolean;
  lastRunAt: string | null;
  /** `stopped` : arrêtée par l’utilisateur, ou coupée par la fermeture d’Alfred. */
  lastStatus: "running" | "ok" | "error" | "stopped" | null;
  lastError: string | null;
  /** `null` en pause ou si la déclaration est invalide. */
  nextRunAt: string | null;
  functionExists: boolean;
  /** Déclaration invalide (deux déclencheurs, heure mal écrite) : elle ne part pas. */
  problem?: string | null;
}

/** Un rythme : un seul des trois est donné. */
export interface Cadence {
  everyMinutes: number | null;
  everySeconds?: number | null;
  at: string | null;
}

export const scheduleKey = (item: Pick<ScheduleItem, "module" | "id">) => `${item.module}/${item.id}`;

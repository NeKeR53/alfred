/** Commandes `schedules.*` du backend (voir `src-tauri/src/schedules.rs`). */
import { messages } from "../../i18n";
import { invoke } from "../../lib/native";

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
  lastStatus: "running" | "ok" | "error" | null;
  lastError: string | null;
  /** `null` en pause ou si la déclaration est invalide. */
  nextRunAt: string | null;
  functionExists: boolean;
  /** Déclaration invalide (deux déclencheurs, heure mal écrite) : elle ne part pas. */
  problem?: string | null;
  /** Le rythme du module, quand l’utilisateur en a choisi un autre pour ce poste (`schedules.setCadence`). */
  declared?: Cadence | null;
}

/** Un rythme : un seul des trois est donné. */
export interface Cadence {
  everyMinutes: number | null;
  everySeconds?: number | null;
  at: string | null;
}

export type RunResult = { ok: true; output: unknown } | { ok: false; error: string };

export const scheduleKey = (item: Pick<ScheduleItem, "module" | "id">) => `${item.module}/${item.id}`;

export const listSchedules = () => invoke<ScheduleItem[]>("schedules.list");
export const setScheduleEnabled = (schedule: string, enabled: boolean) =>
  invoke<null>("schedules.setEnabled", { schedule, enabled });
/**
 * Rythme choisi pour ce poste, gardé dans la base d’Alfred sans réécrire `module.json` ; tout à `null` : celui du
 * module.
 */
export const setScheduleCadence = (schedule: string, cadence: Cadence | null) =>
  invoke<null>("schedules.setCadence", {
    schedule,
    everyMinutes: cadence?.everyMinutes ?? null,
    everySeconds: cadence?.everySeconds ?? null,
    at: cadence?.at ?? null,
  });
export const runScheduleNow = (schedule: string) => invoke<RunResult>("schedules.runNow", { schedule });

/** Heure dite comme on la dit : « 7 h », « 7 h 30 », « 18 h 05 ». */
export function spokenTime(at: string): string {
  const [hours, minutes] = at.split(":").map((part) => Number.parseInt(part, 10));
  if (Number.isNaN(hours)) return at;
  return messages().schedules.spokenTime(hours, minutes ?? 0);
}

/** Rythme lisible : « toutes les 15 minutes », « toutes les 10 secondes », « tous les jours à 8 h ». */
export function cadence(item: Cadence): string {
  const t = messages().schedules;
  if (item.at) return t.dailyAt(spokenTime(item.at));
  if (item.everySeconds) return t.everySeconds(item.everySeconds);
  const minutes = item.everyMinutes ?? 0;
  if (minutes === 1) return t.everyMinute;
  if (minutes % 1440 === 0) return minutes === 1440 ? t.everyDay : t.everyDays(minutes / 1440);
  if (minutes % 60 === 0) return minutes === 60 ? t.everyHour : t.everyHours(minutes / 60);
  return t.everyMinutes(minutes);
}

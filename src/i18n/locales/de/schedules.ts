import type { schedules as reference } from "../fr/schedules";

/** Libellés de la rubrique `schedules` en allemand. Mêmes clés et arguments que `../fr/schedules.ts`. */
export const schedules: typeof reference = {
  spokenTime: (hours: number, minutes: number) => `${hours}:${String(minutes || 0).padStart(2, "0")} Uhr`,
  dailyAt: (time: string) => `täglich um ${time}`,
  everySeconds: (count: number) => `alle ${count} Sekunden`,
  everyMinute: "jede Minute",
  everyDay: "täglich",
  everyDays: (count: number) => `alle ${count} Tage`,
  everyHour: "stündlich",
  everyHours: (count: number) => `alle ${count} Stunden`,
  everyMinutes: (count: number) => `alle ${count} Minuten`,
};

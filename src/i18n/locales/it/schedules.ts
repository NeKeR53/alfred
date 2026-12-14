import type { schedules as reference } from "../fr/schedules";

/** Libellés de la rubrique `schedules` en italien. Mêmes clés et arguments que `../fr/schedules.ts`. */
export const schedules: typeof reference = {
  spokenTime: (hours: number, minutes: number) => `${hours}:${String(minutes || 0).padStart(2, "0")}`,
  dailyAt: (time: string) => `ogni giorno alle ${time}`,
  everySeconds: (count: number) => `ogni ${count} secondi`,
  everyMinute: "ogni minuto",
  everyDay: "ogni giorno",
  everyDays: (count: number) => `ogni ${count} giorni`,
  everyHour: "ogni ora",
  everyHours: (count: number) => `ogni ${count} ore`,
  everyMinutes: (count: number) => `ogni ${count} minuti`,
};

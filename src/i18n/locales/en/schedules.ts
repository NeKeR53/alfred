import type { schedules as reference } from "../fr/schedules";

/** Libellés de la rubrique `schedules` en anglais. Mêmes clés et arguments que `../fr/schedules.ts`. */
export const schedules: typeof reference = {
  spokenTime: (hours: number, minutes: number) => `${hours}:${String(minutes || 0).padStart(2, "0")}`,
  dailyAt: (time: string) => `every day at ${time}`,
  everySeconds: (count: number) => `every ${count} seconds`,
  everyMinute: "every minute",
  everyDay: "every day",
  everyDays: (count: number) => `every ${count} days`,
  everyHour: "every hour",
  everyHours: (count: number) => `every ${count} hours`,
  everyMinutes: (count: number) => `every ${count} minutes`,
};

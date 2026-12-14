import type { schedules as reference } from "../fr/schedules";

/** Libellés de la rubrique `schedules` en espagnol. Mêmes clés et arguments que `../fr/schedules.ts`. */
export const schedules: typeof reference = {
  spokenTime: (hours: number, minutes: number) => `${hours}:${String(minutes || 0).padStart(2, "0")}`,
  dailyAt: (time: string) => `todos los días a las ${time}`,
  everySeconds: (count: number) => `cada ${count} segundos`,
  everyMinute: "cada minuto",
  everyDay: "todos los días",
  everyDays: (count: number) => `cada ${count} días`,
  everyHour: "cada hora",
  everyHours: (count: number) => `cada ${count} horas`,
  everyMinutes: (count: number) => `cada ${count} minutos`,
};

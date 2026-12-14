/** Libellés de la rubrique `schedules`, en français : la référence des autres langues (`../<langue>/schedules.ts`). */
export const schedules = {
  /** Heure dite comme on la dit : « 7 h », « 7 h 30 », « 18 h 05 ». */
  spokenTime: (hours: number, minutes: number) =>
    minutes ? `${hours} h ${String(minutes).padStart(2, "0")}` : `${hours} h`,
  dailyAt: (time: string) => `tous les jours à ${time}`,
  everySeconds: (count: number) => `toutes les ${count} secondes`,
  everyMinute: "toutes les minutes",
  everyDay: "tous les jours",
  everyDays: (count: number) => `tous les ${count} jours`,
  everyHour: "toutes les heures",
  everyHours: (count: number) => `toutes les ${count} heures`,
  everyMinutes: (count: number) => `toutes les ${count} minutes`,
};

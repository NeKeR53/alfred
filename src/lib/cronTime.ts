/** Un planning cron en mots, et son heure réglée sur l’échelle de la fiche d’un agent sans toucher à ses jours. */
import { localDateTime } from "../i18n/format";

const CRON = /^\s*(\d{1,2})\s+(\d{1,2})\s+(\S+)\s+(\S+)\s+(\S+)\s*$/;

/** « 08:00 » si le planning part à une seule heure du jour ; `undefined` pour un rythme plus riche. */
export function cronTime(cron: string): string | undefined {
  const [, minute, hour] = CRON.exec(cron) ?? [];
  if (minute === undefined || hour === undefined || Number(minute) > 59 || Number(hour) > 23) return undefined;
  return `${hour.padStart(2, "0")}:${minute.padStart(2, "0")}`;
}

/** Le même planning, à une autre heure. */
export function withCronTime(cron: string, time: string): string {
  const [hour, minute] = time.split(":").map(Number);
  return cron.trim().replace(/^\S+\s+\S+/, `${minute} ${hour}`);
}

const weekday = localDateTime({ weekday: "short", timeZone: "UTC" });
/** Le 4 janvier 1970 est un dimanche : le jour 0 de cron. */
const dayName = (day: number) => weekday.format(Date.UTC(1970, 0, 4 + (day % 7)));

/** « lun. – ven. », « mer. » ; vide tous les jours, `undefined` si les jours ne se disent pas en quelques mots. */
export function cronDays(cron: string): string | undefined {
  const [, , , date, month, days] = CRON.exec(cron) ?? [];
  if (date !== "*" || month !== "*" || !days) return undefined;
  if (days === "*") return "";
  if (!/^[0-7](?:-[0-7])?(?:,[0-7](?:-[0-7])?)*$/.test(days)) return undefined;
  return days
    .split(",")
    .map((part) =>
      part
        .split("-")
        .map((day) => dayName(Number(day)))
        .join(" – "),
    )
    .join(", ");
}

/** Un champ cron en liste de valeurs, comme le cœur le lit (`automations/cron.rs`) ; `undefined` s’il est mal écrit. */
function cronField(text: string, min: number, max: number): number[] | undefined {
  const values = new Set<number>();
  for (const part of text.split(",")) {
    const [, from, to, step] = /^(\*|\d+)(?:-(\d+))?(?:\/([1-9]\d*))?$/.exec(part) ?? [];
    if (from === undefined) return undefined;
    const start = from === "*" ? min : Number(from);
    const end = to !== undefined ? Number(to) : from === "*" || step !== undefined ? max : start;
    if (start < min || end > max) return undefined;
    for (let value = start; value <= end; value += Number(step ?? 1)) values.add(value);
  }
  return [...values].sort((a, b) => a - b);
}

/** Les heures où un planning part ce jour-là, de 0 à 24 (`7.5` : 7:30) ; vide un autre jour, ou s’il est mal écrit. */
export function cronHours(cron: string, day: Date): number[] {
  const texts = cron.trim().split(/\s+/);
  if (texts.length !== 5) return [];
  const [minutes, hours, dates, months, weekdays] = [
    cronField(texts[0] as string, 0, 59),
    cronField(texts[1] as string, 0, 23),
    cronField(texts[2] as string, 1, 31),
    cronField(texts[3] as string, 1, 12),
    cronField(texts[4] as string, 0, 7),
  ];
  if (!minutes || !hours || !dates || !months || !weekdays) return [];
  const onDate = dates.includes(day.getDate());
  const onWeekday = weekdays.some((value) => value % 7 === day.getDay());
  // Jour du mois et jour de la semaine donnés tous les deux : l’un ou l’autre suffit, comme dans le cœur.
  const isDue = texts[2] !== "*" && texts[4] !== "*" ? onDate || onWeekday : onDate && onWeekday;
  if (!isDue || !months.includes(day.getMonth() + 1)) return [];
  return hours.flatMap((hour) => minutes.map((minute) => hour + minute / 60));
}

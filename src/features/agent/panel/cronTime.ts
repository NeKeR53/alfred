/** Heure d’un planning cron, pour la régler sur l’échelle de la fiche d’un agent sans toucher à ses jours. */
import { localDateTime } from "../../../i18n/format";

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

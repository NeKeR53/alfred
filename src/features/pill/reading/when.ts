/** La date d’un mail, courte : l’heure aujourd’hui, sinon le jour. La date entière reste dans l’en-tête déplié. */
import { formatDate } from "../../../i18n/format";

const TODAY = /^(?:aujourd['’]hui|today|heute|hoy|oggi)\b,?\s*/i;
const WEEKDAY = /^\p{L}+\.?,?\s+(?=\d{1,2}\b)/u;
const AT = /\s*(?:,|\s(?:à|at|um|a las|alle(?: ore)?))\s*(?=\d{1,2}\s*[:h]\s*\d{2})/i;

export function shortWhen(date: string, now = new Date()): string {
  if (/^\d{4}-\d{2}-\d{2}(?:[T ]|$)/.test(date)) {
    const day = new Date(date.length === 10 ? `${date}T00:00` : date);
    const time: Intl.DateTimeFormatOptions = date.length === 10 ? {} : { hour: "2-digit", minute: "2-digit" };
    if (day.toDateString() === now.toDateString() && date.length > 10) return formatDate(day, time);
    return formatDate(day, { day: "numeric", month: "short", ...time });
  }
  const said = date.trim();
  const today = said.replace(TODAY, "").replace(/^(?:à|at|um|a las|alle(?: ore)?)\s+/i, "");
  if (TODAY.test(said) && today) return today;
  return said
    .replace(WEEKDAY, "")
    .replace(new RegExp(`\\s+${now.getFullYear()}\\b`), "")
    .replace(AT, " ");
}

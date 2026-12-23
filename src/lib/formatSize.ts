import { messages } from "../i18n";
import { formatNumber } from "../i18n/format";

/** Une taille en Ko, Mo ou Go de 1 000, comme `FormattedValue` de socle-ui : une même page ne compte pas de deux façons. */
export function formatSize(bytes: number): string {
  const [byte, ...units] = messages().backups.sizeUnits;
  if (bytes < 1000) return `${bytes} ${byte}`;
  let value = bytes / 1000;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return `${formatNumber(value, { maximumFractionDigits: value < 10 ? 1 : 0 })} ${units[unit]}`;
}

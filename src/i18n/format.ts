/**
 * Dates, heures et nombres dans la langue de l’interface (étiquette BCP 47 de `locale` dans chaque fichier de
 * langue). Les formats sont gardés par langue et par options : un appel par ligne d’un tableau ne recrée rien.
 */
import { messages } from "./index";

/** Étiquette de la langue en cours pour `Intl` (« fr-FR », « en-US »…). */
export function intlLocale(): string {
  return messages().locale;
}

const cache = new Map<string, Intl.DateTimeFormat | Intl.NumberFormat | Intl.RelativeTimeFormat>();

function cached<T extends Intl.DateTimeFormat | Intl.NumberFormat | Intl.RelativeTimeFormat>(
  kind: string,
  options: object | undefined,
  build: (locale: string) => T,
): T {
  const locale = intlLocale();
  const key = `${kind}\u0000${locale}\u0000${JSON.stringify(options ?? {})}`;
  let format = cache.get(key) as T | undefined;
  if (!format) {
    format = build(locale);
    cache.set(key, format);
  }
  return format;
}

export function dateTimeFormat(options?: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  return cached("date", options, (locale) => new Intl.DateTimeFormat(locale, options));
}

export function numberFormat(options?: Intl.NumberFormatOptions): Intl.NumberFormat {
  return cached("number", options, (locale) => new Intl.NumberFormat(locale, options));
}

export function relativeTimeFormat(options?: Intl.RelativeTimeFormatOptions): Intl.RelativeTimeFormat {
  return cached("relative", options, (locale) => new Intl.RelativeTimeFormat(locale, options));
}

/** Date ISO lisible ; une date illisible est rendue telle quelle. */
export function formatDate(iso: string | number | Date, options: Intl.DateTimeFormatOptions): string {
  const date = iso instanceof Date ? iso : new Date(iso);
  return Number.isNaN(date.getTime()) ? String(iso) : dateTimeFormat(options).format(date);
}

export function formatNumber(value: number, options?: Intl.NumberFormatOptions): string {
  return numberFormat(options).format(value);
}

/** Liste lisible dans la langue en cours : « A, B et C », « A, B, and C ». */
export function formatList(items: string[]): string {
  return new Intl.ListFormat(intlLocale(), { style: "long", type: "conjunction" }).format(items);
}

/**
 * Format gardé dans une constante de module, qui suit pourtant la langue en cours : `format()` prend le format de la
 * langue au moment de l’appel. Remplace `new Intl.DateTimeFormat("fr-FR", …)` sans changer les appels.
 */
export function localDateTime(options?: Intl.DateTimeFormatOptions) {
  return { format: (value?: Date | number) => dateTimeFormat(options).format(value) };
}

export function localNumber(options?: Intl.NumberFormatOptions) {
  return { format: (value: number | bigint) => numberFormat(options).format(value) };
}

export function localRelativeTime(options?: Intl.RelativeTimeFormatOptions) {
  return {
    format: (value: number, unit: Intl.RelativeTimeFormatUnit) => relativeTimeFormat(options).format(value, unit),
  };
}

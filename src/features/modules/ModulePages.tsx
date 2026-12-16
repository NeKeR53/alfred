/** Pages d’un module rangées par section, et les phrases qui disent à quoi sert un service. */
import type { AlfredMessages } from "../../i18n";

/** « A », « A et B », « A, B et C », dans la langue de `t`. */
export function listing(t: AlfredMessages, items: string[]): string {
  return new Intl.ListFormat(t.locale, { style: "long", type: "conjunction" }).format(items);
}

/**
 * Langues d’Alfred : un fichier par langue dans ce dossier, inscrit ci-dessous. Les codes sont ceux de socle-ui
 * (`SOCLE_LOCALES`) : une langue d’Alfred a aussi ses libellés internes dans socle-ui. Le français (`fr.ts`) est la
 * référence ; `locales.test.ts` vérifie que chaque langue a exactement ses clés et ses arguments.
 * Ajouter une langue : docs/langues-et-themes.md.
 */
import type { SocleLocale } from "socle-ui";
import { de } from "./de";
import { en } from "./en";
import { es } from "./es";
import { type AlfredMessages, fr } from "./fr";
import { it } from "./it";

export const ALFRED_LOCALES: ReadonlyArray<{ id: SocleLocale; messages: AlfredMessages }> = [
  { id: "fr", messages: fr },
  { id: "en", messages: en },
  { id: "es", messages: es },
  { id: "it", messages: it },
  { id: "de", messages: de },
];

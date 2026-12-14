/**
 * Langues d’Alfred, sur le modèle de socle-ui (D-636) : un fichier par langue dans `locales/`, le français pour
 * référence, une liste d’inscription (`locales/index.ts`). Aucune dépendance : les libellés sont des objets
 * TypeScript, les pluriels des fonctions écrites selon les règles de chaque langue.
 *
 * - Dans un composant : `const t = useT();` puis `t.appearance.language`, `t.space.files(3)`.
 * - Hors d’un composant (notification d’un store, message d’erreur) : `messages()`, la langue en cours.
 * - Dates et nombres : `format.ts`, qui suit la même langue.
 *
 * Une clé absente d’une langue prend le libellé français : une traduction en cours n’efface jamais un texte.
 * Ajouter une langue ou un libellé : docs/langues-et-themes.md.
 */
import type { SocleLocale } from "socle-ui";
import { create } from "zustand";
import { ALFRED_LOCALES } from "./locales";
import { type AlfredMessages, fr } from "./locales/fr";

export { ALFRED_LOCALES } from "./locales";
export type { AlfredMessages } from "./locales/fr";

/** Langue en cours de l’interface : posée par les préférences d’apparence (`shell/appearance.ts`). */
export const useLocale = create<{ locale: SocleLocale }>(() => ({ locale: "fr" }));

export function setLocale(locale: SocleLocale) {
  if (useLocale.getState().locale === locale) return;
  useLocale.setState({ locale });
  // Langue du document : lecteurs d’écran, césure, correcteur orthographique.
  if (typeof document !== "undefined") document.documentElement.lang = locale;
}

type Tree = { [key: string]: unknown };

const isTree = (value: unknown): value is Tree => typeof value === "object" && value !== null && !Array.isArray(value);

/** Copie de `base` où chaque libellé présent dans `over` le remplace ; une clé absente garde celui de `base`. */
function withFallback(base: Tree, over: Tree | undefined): Tree {
  if (!over) return base;
  const merged: Tree = {};
  for (const [key, value] of Object.entries(base)) {
    const replacement = over[key];
    if (isTree(value)) merged[key] = withFallback(value, isTree(replacement) ? replacement : undefined);
    else merged[key] = typeof replacement === typeof value ? replacement : value;
  }
  return merged;
}

const resolved = new Map<string, AlfredMessages>();

/** Libellés complets d’une langue ; un code inconnu rend le français. Le même objet pour la même langue. */
export function alfredMessages(locale: string): AlfredMessages {
  const known = resolved.get(locale);
  if (known) return known;
  const entry = ALFRED_LOCALES.find((candidate) => candidate.id === locale);
  const messages = entry
    ? (withFallback(fr as unknown as Tree, entry.messages as unknown as Tree) as unknown as AlfredMessages)
    : fr;
  resolved.set(locale, messages);
  return messages;
}

/** Libellés de la langue en cours, hors d’un composant. */
export function messages(): AlfredMessages {
  return alfredMessages(useLocale.getState().locale);
}

/** Libellés de la langue en cours ; le composant se redessine quand elle change. */
export function useT(): AlfredMessages {
  return alfredMessages(useLocale((state) => state.locale));
}

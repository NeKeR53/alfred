/**
 * États rafraîchis par le cœur : chaque état suivi (un état et son jeu de paramètres, pour un compte), ses abonnés
 * (pages, fonctions, automatisations), sa politique de rafraîchissement et son dernier passage (`states.overview`,
 * `src-tauri/src/functions/state_refresh.rs`). Un état s’arrête quand son dernier abonné part.
 *
 * Fraîcheur : l’âge maximal de chaque état déclaré (`states.freshness`). Une valeur plus jeune s’affiche sans être
 * relue ; plus vieille, elle se relit à l’ouverture et au retour sur une page. La valeur du fournisseur est le défaut ;
 * l’utilisateur en choisit une autre (`states.setMaxAge`), depuis le bloc de l’état dans la page Activité.
 */

import { messages } from "../../i18n";

export interface Refresher {
  key: string;
  state: string;
  description: string;
  params: Record<string, unknown>;
  instance: string;
  examples: boolean;
  subscribers: string[];
  every: number | null;
  incremental: boolean;
  mode: "subscribed" | "always" | null;
  function: string | null;
  running: boolean;
  runs: number;
  lastRunAt: number | null;
  lastError: string | null;
  failures: number;
  /** Âge maximal appliqué, en secondes. */
  maxAge?: number;
  /** Dernière lecture réussie (ms). */
  checkedAt?: number | null;
}

/** Un état déclaré, son âge maximal chez le fournisseur et celui choisi par l’utilisateur. */
export interface Freshness {
  state: string;
  module: string;
  description: string;
  defaultMaxAge: number;
  maxAge: number | null;
  every: number | null;
}

/** Âges proposés, en secondes. */
const AGES = [30, 60, 300, 900, 1800, 3600, 4 * 3600, 86_400];

/** « 30 s », « 5 min », « 1 h », « 1 jour ». */
export function duration(seconds: number): string {
  const t = messages().states;
  if (seconds < 60) return t.seconds(seconds);
  if (seconds < 3600) return t.minutes(Math.round(seconds / 60));
  if (seconds < 86_400) return t.hours(Math.round(seconds / 3600));
  return t.days(Math.round(seconds / 86_400));
}

/** Choix de l’âge maximal d’un état : le défaut du fournisseur, puis les âges proposés. */
export function ageOptions(freshness: Freshness) {
  const ages = [...new Set([...AGES, ...(freshness.maxAge ? [freshness.maxAge] : [])])].sort((a, b) => a - b);
  return [
    { id: "default", label: messages().states.providerDefault(duration(freshness.defaultMaxAge)) },
    ...ages.map((age) => ({ id: String(age), label: duration(age) })),
  ];
}

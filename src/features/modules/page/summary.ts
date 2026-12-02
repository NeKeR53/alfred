import type { StatusTone } from "socle-ui";
import type { ModuleOverview } from "../store";

/**
 * Résumés du pied des listes de la page Modules (`summary` de ListPage, D-455) : « nombre + état » en minuscules,
 * jamais une phrase à zéro, ce qui compte le plus d’abord, 3 phrases au plus. Ils disent l’état de toute la
 * collection, pas de la vue filtrée.
 */

/** « 1 mise à jour », « 2 mises à jour » ; rien à zéro. */
export function phrase(count: number, one: string, other: string): string | false {
  if (count <= 0) return false;
  return `${count} ${count === 1 ? one : other}`;
}

/** Installés : modules à configurer, mises à jour à faire, partages en échec (ordre de la maquette). */
export function installedSummary(modules: readonly ModuleOverview[]): (string | false)[] {
  // Un module désactivé n’attend pas sa configuration : il ne compte pas.
  const toConfigure = modules.filter((module) => !module.setup.ready && !module.hidden).length;
  const updates = modules.filter(
    (module) => module.update?.available && !module.update.pinned && !module.update.blocked,
  ).length;
  const failedShares = modules.filter((module) => module.share?.lastError).length;
  return [
    phrase(toConfigure, "à configurer", "à configurer"),
    phrase(updates, "mise à jour", "mises à jour"),
    phrase(failedShares, "partage en échec", "partages en échec"),
  ];
}

/** Catalogue : modules illisibles, puis mises à jour offertes à un module déjà installé. */
export function catalogSummary(states: readonly (string | null)[]): (string | false)[] {
  const count = (state: string) => states.filter((candidate) => candidate === state).length;
  return [
    phrase(count("Illisible"), "illisible", "illisibles"),
    phrase(count("Mise à jour"), "mise à jour", "mises à jour"),
  ];
}

/** Comptes et clés : en erreur (ton danger), puis à compléter (ton pending). */
export function accountsSummary(tones: readonly (StatusTone | undefined)[]): (string | false)[] {
  const count = (tone: StatusTone) => tones.filter((candidate) => candidate === tone).length;
  return [phrase(count("danger"), "en erreur", "en erreur"), phrase(count("pending"), "à compléter", "à compléter")];
}

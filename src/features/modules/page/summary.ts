import type { StatusTone } from "socle-ui";
import { type AlfredMessages, messages } from "../../../i18n";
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

/** Une phrase par nombre, dans la langue de `t` ; rien à zéro. */
const say = (count: number, text: (count: number) => string): string | false => count > 0 && text(count);

/** Installés : modules à configurer, mises à jour à faire, partages en échec (ordre de la maquette). */
export function installedSummary(
  modules: readonly ModuleOverview[],
  t: AlfredMessages = messages(),
): (string | false)[] {
  // Un module désactivé n’attend pas sa configuration : il ne compte pas.
  const toConfigure = modules.filter((module) => !module.setup.ready && !module.hidden).length;
  const updates = modules.filter(
    (module) => module.update?.available && !module.update.pinned && !module.update.blocked,
  ).length;
  const failedShares = modules.filter((module) => module.share?.lastError).length;
  return [
    say(toConfigure, t.modules.summary.toConfigure),
    say(updates, t.modules.summary.updates),
    say(failedShares, t.modules.summary.failedShares),
  ];
}

/** Catalogue : modules illisibles, puis mises à jour offertes à un module déjà installé (états de `t`). */
export function catalogSummary(states: readonly (string | null)[], t: AlfredMessages = messages()): (string | false)[] {
  const count = (state: string) => states.filter((candidate) => candidate === state).length;
  return [
    say(count(t.modules.catalog.states.unreadable), t.modules.summary.unreadable),
    say(count(t.modules.catalog.states.update), t.modules.summary.updates),
  ];
}

/** Comptes et clés : en erreur (ton danger), puis à compléter (ton pending). */
export function accountsSummary(
  tones: readonly (StatusTone | undefined)[],
  t: AlfredMessages = messages(),
): (string | false)[] {
  const count = (tone: StatusTone) => tones.filter((candidate) => candidate === tone).length;
  return [say(count("danger"), t.modules.summary.failing), say(count("pending"), t.modules.summary.toComplete)];
}

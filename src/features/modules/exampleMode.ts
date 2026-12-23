/** Données d’exemple d’un module : a-t-il de quoi en montrer ? L’interrupteur est sur sa page des Réglages. */
import type { ModuleSummary, Snapshot } from "../../lib/types";

/** Fonctions de connecteur du module et de ses dépendances, celles qui rendent un exemple dans ce mode. */
function connectors(snapshot: Snapshot, module: ModuleSummary) {
  const reached = new Set([module.id, ...module.requires.map((required) => required.module)]);
  return snapshot.functions.filter((fn) => reached.has(fn.module) && (fn.uses.clients ?? []).length > 0);
}

/** Le module a-t-il quelque chose à montrer en données d’exemple ? */
export function hasExampleMode(module: ModuleSummary, snapshot: Snapshot): boolean {
  return connectors(snapshot, module).length > 0 || module.clients.length > 0;
}

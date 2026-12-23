/**
 * Ce qui attend l’utilisateur, à côté de chaque rubrique du menu. Lu dans ce qu’Alfred tient déjà en mémoire : aucune
 * commande. Un état pas encore lu ne montre aucun nombre.
 */
import { useActivityAttention } from "../activity/useTracked";
import type { ModuleUpdate } from "../modules/api";
import { accountsToFix } from "../modules/page/accountRows";
import { countPendingUpdates, type ModuleOverview, useModules } from "../modules/store";

/** Un module attend un geste : son réglage à finir, sa mise à jour à faire, son partage en échec. */
function waitingModules(modules: readonly ModuleOverview[], updates: readonly ModuleUpdate[]): number {
  return modules.filter((module) => {
    if (module.hidden) return false;
    const update = updates.find((candidate) => candidate.module === module.module);
    return (
      !module.setup.ready || Boolean(module.share?.lastError) || (update ? countPendingUpdates([update]) > 0 : false)
    );
  }).length;
}

export function useRubricCounts(): Record<string, number> {
  const autos = useActivityAttention();
  const modules = useModules((state) =>
    state.overview ? waitingModules(state.overview, state.updates) : countPendingUpdates(state.updates),
  );
  const comptes = useModules((state) => (state.accounts ? accountsToFix(state.accounts) : 0));
  return { autos, modules, comptes };
}

/**
 * Store du partage en équipe : l’état de chaque module partagé (`teamSync.status`, API existante). Un échec de
 * synchronisation (toutes les deux minutes) se voit dans la page Activité et par une notification, une fois par
 * nouvel échec.
 */
import { messages } from "../../i18n";
import { invoke } from "../../lib/native";
import type { ModuleSummary } from "../../lib/types";
import { createDomainStore } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";

export interface SyncLink {
  url: string;
  lastSync: string | null;
  lastError: string | null;
  received: number;
  sent: number;
  conflicts: number;
}

export interface SyncStatus {
  module: string;
  tables: string[];
  problems: string[];
  link: SyncLink | null;
  outcome?: { received: number; sent: number; conflicts: number };
}

/** Modules de l’espace qui partagent des tables. */
export const sharedModules = (modules: ModuleSummary[] | undefined) =>
  (modules ?? []).filter((module) => (module.sync ?? []).length > 0);

/** Les échecs nouveaux : un module dont l’erreur apparaît ou change (à la première lecture, toute erreur). */
export function newFailures(next: SyncStatus[], previous: SyncStatus[] | undefined): SyncStatus[] {
  return next.filter((status) => {
    const error = status.link?.lastError;
    if (!error) return false;
    const before = previous?.find((other) => other.module === status.module)?.link?.lastError;
    return before !== error;
  });
}

export const teamSyncStore = createDomainStore<SyncStatus[]>({
  name: "partage en équipe",
  read: async () => {
    const shared = sharedModules(useShell.getState().snapshot?.modules);
    if (!shared.length) return [];
    // Tous les modules partagés en un appel, au lieu d’un par module.
    const statuses = await invoke<Array<SyncStatus | undefined>>("teamSync.statuses", {
      modules: shared.map((module) => module.id),
    });
    return statuses.filter((status): status is SyncStatus => Boolean(status?.module));
  },
  events: ["teamSync:changed", "space:changed"],
  onRead: (next, previous) => {
    const names = new Map((useShell.getState().snapshot?.modules ?? []).map((module) => [module.id, module.name]));
    for (const failed of newFailures(next, previous)) {
      notify({
        title: messages().teamSync.failed(names.get(failed.module) ?? failed.module),
        description: failed.link?.lastError ?? undefined,
        tone: "error",
      });
    }
  },
});

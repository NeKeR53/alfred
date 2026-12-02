/**
 * Store des tâches de fond : celles d’un module (sa fiche), ou les tâches ouvertes de l’espace (en attente, en
 * cours, en échec : la page Activité). Le cœur les lit sans plafond global (`jobs.list { module }` ou `{ open }`).
 */
import { invoke } from "../../lib/native";
import { createDomainStore, storeFamily } from "../../shell/domainStore";
import type { JobItem } from "./ModuleJobs";

/** `"*"` : les tâches ouvertes de tout l’espace ; sinon un module. */
export const jobsStore = storeFamily((scope: string) =>
  createDomainStore<JobItem[]>({
    name: `tâches ${scope}`,
    read: async () => (await invoke<JobItem[]>("jobs.list", scope === "*" ? { open: true } : { module: scope })) ?? [],
    events: ["jobs:changed"],
  }),
);

export type JobAction = "jobs.cancel" | "jobs.resume" | "jobs.remove";

/** Annuler, reprendre, retirer : mise à jour optimiste, puis l’événement `jobs:changed` relit. */
export async function actOnJob(scope: string, job: JobItem, command: JobAction): Promise<void> {
  const store = jobsStore(scope);
  const rollback = store.patch((jobs) =>
    command === "jobs.remove"
      ? jobs.filter((other) => other.id !== job.id)
      : jobs.map((other) =>
          other.id !== job.id
            ? other
            : command === "jobs.cancel"
              ? { ...other, cancelRequested: true }
              : { ...other, status: "queued" as const, error: null },
        ),
  );
  try {
    await invoke(command, { id: job.id });
  } catch (failure) {
    rollback();
    throw failure;
  }
}

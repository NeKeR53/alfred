/**
 * Store des tâches de fond ouvertes de l’espace (en attente, en cours, en échec), pour la page Activité et les
 * Réglages. Le cœur les lit sans plafond global (`jobs.list { open }`).
 */
import { invoke } from "../../lib/native";
import { createDomainStore } from "../../shell/domainStore";

export interface JobItem {
  id: string;
  module: string;
  function: string;
  title: string;
  step: number;
  status: "queued" | "running" | "done" | "failed" | "cancelled";
  progress: number | null;
  message: string | null;
  error: string | null;
  attempts: number;
  cancelRequested: boolean;
  createdAt: string;
  updatedAt: string;
  finishedAt: string | null;
}

export const openJobsStore = createDomainStore<JobItem[]>({
  name: "tâches ouvertes",
  read: async () => (await invoke<JobItem[]>("jobs.list", { open: true })) ?? [],
  events: ["jobs:changed"],
});

type JobAction = "jobs.cancel" | "jobs.resume" | "jobs.remove";

/** Annuler, reprendre, retirer : mise à jour optimiste, puis l’événement `jobs:changed` relit. */
export async function actOnJob(job: JobItem, command: JobAction): Promise<void> {
  const rollback = openJobsStore.patch((jobs) =>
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

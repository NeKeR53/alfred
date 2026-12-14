import { Play, Trash2, X } from "lucide-react";
import type { Action, SettingsSection } from "socle-ui";
import { useStore } from "zustand";
import { localDateTime, localNumber } from "../../i18n/format";
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { actOnJob, type JobAction, jobsStore } from "./store";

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

const STATUS = {
  queued: { label: "En attente", tone: "neutral" },
  running: { label: "En cours", tone: "pending" },
  done: { label: "Terminée", tone: "success" },
  failed: { label: "Échec", tone: "danger" },
  cancelled: { label: "Annulée", tone: "neutral" },
} as const;

const dateTime = localDateTime({ dateStyle: "medium", timeStyle: "short" });
const percent = localNumber({ style: "percent", maximumFractionDigits: 0 });

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Avancement lisible : pourcentage s’il est connu, sinon le nombre d’étapes faites. */
export function advancement(job: JobItem): string {
  const steps = `${job.step} étape${job.step > 1 ? "s" : ""}`;
  return job.progress === null ? steps : `${percent.format(job.progress)} · ${steps}`;
}

/**
 * Section « Tâches de fond » de la fiche d’un module : ses travaux longs, leur progression, annuler ou reprendre ;
 * aucune section quand le module n’en a lancé aucun. `module` absent : aucune fiche ouverte. Les tâches viennent du
 * store (`jobs.list { module }`, sans plafond) ; une action ne relit pas, `jobs:changed` s’en charge.
 */
export function useJobsSection(module: string | undefined): SettingsSection | null {
  const store = jobsStore(module ?? "");
  useRetain(module ? store : undefined);
  const jobs = useStore(store.useStore, (state) => state.data);
  const error = useStore(store.useStore, (state) => state.error);

  if (!module) return null;
  const act = async (job: JobItem, command: JobAction, failure: string) => {
    try {
      await actOnJob(module, job, command);
    } catch (problem) {
      notify({ title: failure, description: errorMessage(problem), tone: "error" });
    }
  };
  const actionOf = (job: JobItem): Action =>
    job.status === "queued" || job.status === "running"
      ? {
          id: "cancel",
          label: `Annuler la tâche ${job.title}`,
          icon: <X size={16} aria-hidden="true" />,
          isDisabled: job.cancelRequested,
          onPress: () => act(job, "jobs.cancel", "La tâche n’a pas été annulée"),
        }
      : job.status === "failed" || job.status === "cancelled"
        ? {
            id: "resume",
            label: `Reprendre la tâche ${job.title}`,
            icon: <Play size={16} aria-hidden="true" />,
            onPress: () => act(job, "jobs.resume", "La tâche n’a pas repris"),
          }
        : {
            id: "remove",
            label: `Retirer la tâche ${job.title}`,
            icon: <Trash2 size={16} aria-hidden="true" />,
            onPress: () => act(job, "jobs.remove", "La tâche n’a pas été retirée"),
          };

  if (!jobs || jobs.length === 0) {
    return error
      ? { id: "jobs", title: "Tâches de fond", emptyMessage: `Les tâches n’ont pas pu être lues : ${error}` }
      : null;
  }
  return {
    id: "jobs",
    title: "Tâches de fond",
    description: "Travaux longs lancés par le module ; ils reprennent où ils en étaient à la réouverture d’Alfred.",
    settings: jobs.map((job) => ({
      type: "item",
      id: job.id,
      label: job.title,
      description: [
        `Fonction ${job.function}`,
        job.status === "failed" && job.error ? job.error : job.message,
        advancement(job),
        `lancée le ${dateTime.format(new Date(job.createdAt))}`,
      ]
        .filter(Boolean)
        .join(" · "),
      tags: [
        {
          label: job.cancelRequested ? "Annulation…" : STATUS[job.status].label,
          tone: STATUS[job.status].tone,
        },
      ],
      actions: [actionOf(job)],
    })),
  };
}

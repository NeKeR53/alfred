import type { jobs as reference } from "../fr/jobs";

/** Libellés de la rubrique `jobs` en anglais. Mêmes clés et arguments que `../fr/jobs.ts`. */
export const jobs: typeof reference = {
  status: {
    queued: "Waiting",
    running: "Running",
    done: "Done",
    failed: "Failed",
    cancelled: "Cancelled",
  },
  steps: (count: number) => `${count} ${count === 1 ? "step" : "steps"}`,
  cancel: (title: string) => `Cancel the task ${title}`,
  notCancelled: "The task was not cancelled",
  resume: (title: string) => `Resume the task ${title}`,
  notResumed: "The task did not resume",
  remove: (title: string) => `Remove the task ${title}`,
  notRemoved: "The task was not removed",
  title: "Background tasks",
  notRead: (error: string) => `The tasks could not be read: ${error}`,
  description: "Long jobs started by the module; they pick up where they left off when Alfred reopens.",
  function: (name: string) => `Function ${name}`,
  startedOn: (date: string) => `started on ${date}`,
  cancelling: "Cancelling…",
};

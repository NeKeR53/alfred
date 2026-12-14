import type { jobs as reference } from "../fr/jobs";

/** Libellés de la rubrique `jobs` en espagnol. Mêmes clés et arguments que `../fr/jobs.ts`. */
export const jobs: typeof reference = {
  status: {
    queued: "En espera",
    running: "En curso",
    done: "Terminada",
    failed: "Error",
    cancelled: "Cancelada",
  },
  steps: (count: number) => `${count} ${count === 1 ? "paso" : "pasos"}`,
  cancel: (title: string) => `Cancelar la tarea ${title}`,
  notCancelled: "La tarea no se ha cancelado",
  resume: (title: string) => `Reanudar la tarea ${title}`,
  notResumed: "La tarea no se ha reanudado",
  remove: (title: string) => `Retirar la tarea ${title}`,
  notRemoved: "La tarea no se ha retirado",
  title: "Tareas en segundo plano",
  notRead: (error: string) => `No se han podido leer las tareas: ${error}`,
  description: "Trabajos largos iniciados por el módulo; continúan donde se quedaron al volver a abrir Alfred.",
  function: (name: string) => `Función ${name}`,
  startedOn: (date: string) => `iniciada el ${date}`,
  cancelling: "Cancelando…",
};

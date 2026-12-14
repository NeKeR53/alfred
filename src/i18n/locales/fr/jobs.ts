/** Libellés de la rubrique `jobs`, en français : la référence des autres langues (`../<langue>/jobs.ts`). */
export const jobs = {
  status: {
    queued: "En attente",
    running: "En cours",
    done: "Terminée",
    failed: "Échec",
    cancelled: "Annulée",
  },
  steps: (count: number) => `${count} ${count > 1 ? "étapes" : "étape"}`,
  cancel: (title: string) => `Annuler la tâche ${title}`,
  notCancelled: "La tâche n’a pas été annulée",
  resume: (title: string) => `Reprendre la tâche ${title}`,
  notResumed: "La tâche n’a pas repris",
  remove: (title: string) => `Retirer la tâche ${title}`,
  notRemoved: "La tâche n’a pas été retirée",
  title: "Tâches de fond",
  notRead: (error: string) => `Les tâches n’ont pas pu être lues : ${error}`,
  description: "Travaux longs lancés par le module ; ils reprennent où ils en étaient à la réouverture d’Alfred.",
  function: (name: string) => `Fonction ${name}`,
  startedOn: (date: string) => `lancée le ${date}`,
  cancelling: "Annulation…",
};

import type { jobs as reference } from "../fr/jobs";

/** Libellés de la rubrique `jobs` en italien. Mêmes clés et arguments que `../fr/jobs.ts`. */
export const jobs: typeof reference = {
  status: {
    queued: "In attesa",
    running: "In corso",
    done: "Terminata",
    failed: "Non riuscita",
    cancelled: "Annullata",
  },
  steps: (count: number) => `${count} ${count === 1 ? "passaggio" : "passaggi"}`,
  cancel: (title: string) => `Annulla l’attività ${title}`,
  notCancelled: "L’attività non è stata annullata",
  resume: (title: string) => `Riprendi l’attività ${title}`,
  notResumed: "L’attività non è ripresa",
  remove: (title: string) => `Rimuovi l’attività ${title}`,
  notRemoved: "L’attività non è stata rimossa",
  title: "Attività in background",
  notRead: (error: string) => `Non è stato possibile leggere le attività: ${error}`,
  description: "Lavori lunghi avviati dal modulo; riprendono da dove erano rimasti alla riapertura di Alfred.",
  function: (name: string) => `Funzione ${name}`,
  startedOn: (date: string) => `avviata il ${date}`,
  cancelling: "Annullamento…",
};

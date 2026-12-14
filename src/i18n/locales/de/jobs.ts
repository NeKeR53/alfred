import type { jobs as reference } from "../fr/jobs";

/** Libellés de la rubrique `jobs` en allemand. Mêmes clés et arguments que `../fr/jobs.ts`. */
export const jobs: typeof reference = {
  status: {
    queued: "Wartend",
    running: "Läuft",
    done: "Beendet",
    failed: "Fehlgeschlagen",
    cancelled: "Abgebrochen",
  },
  steps: (count: number) => `${count} ${count === 1 ? "Schritt" : "Schritte"}`,
  cancel: (title: string) => `Aufgabe ${title} abbrechen`,
  notCancelled: "Die Aufgabe wurde nicht abgebrochen",
  resume: (title: string) => `Aufgabe ${title} fortsetzen`,
  notResumed: "Die Aufgabe wurde nicht fortgesetzt",
  remove: (title: string) => `Aufgabe ${title} entfernen`,
  notRemoved: "Die Aufgabe wurde nicht entfernt",
  title: "Hintergrundaufgaben",
  notRead: (error: string) => `Die Aufgaben konnten nicht gelesen werden: ${error}`,
  description:
    "Lange Arbeiten, die das Modul gestartet hat; sie machen beim erneuten Öffnen von Alfred dort weiter, wo sie aufgehört haben.",
  function: (name: string) => `Funktion ${name}`,
  startedOn: (date: string) => `gestartet am ${date}`,
  cancelling: "Wird abgebrochen…",
};

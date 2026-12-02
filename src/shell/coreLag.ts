/**
 * Retard sur le cœur. Le cœur garde 1 024 événements par interface ; au-delà, les plus anciens sont perdus pour elle et
 * il le lui dit (`events:lagged`). Ce qui suit le cœur se relit alors, par sa relecture habituelle (`onCoreCatchUp`).
 *
 * Le regroupement est celui des stores de domaine : une relecture au calme, une par seconde au plus si le retard dure,
 * une seule à la fois, et une relecture sans réponse ne retient pas les suivantes au-delà de 5 s.
 */
import { createDomainStore } from "./domainStore";

const readers = new Set<() => unknown>();
/** Une annonce attend sa relecture : le premier abonnement ou un changement d’espace n’en est pas une. */
let missed = false;

async function readAll() {
  if (!missed) return;
  missed = false;
  // Une relecture en échec garde ce qui est affiché ; les autres se font quand même.
  for (const outcome of await Promise.allSettled([...readers].map(async (read) => read())))
    if (outcome.status === "rejected") console.warn("Retard sur le cœur, relecture en échec :", outcome.reason);
}

let started = false;

/** À la première abonnée, pas au chargement : le magasin de la coquille n’existe pas encore. */
function start() {
  if (started) return;
  started = true;
  createDomainStore({
    name: "retard sur le cœur",
    read: readAll,
    events: ["events:lagged"],
    accept: () => {
      missed = true;
      return true;
    },
  }).retain();
}

/** Appelle `read` quand cette interface a perdu des événements du cœur ; rend la fonction de désabonnement. */
export function onCoreCatchUp(read: () => unknown): () => void {
  // Une entrée par abonnement : la même fonction abonnée deux fois se désabonne séparément.
  const reader = () => read();
  readers.add(reader);
  start();
  return () => {
    readers.delete(reader);
  };
}

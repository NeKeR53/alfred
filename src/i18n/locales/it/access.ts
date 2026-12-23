import type { access as reference } from "../fr/access";

/** Libellés de la rubrique `access` en italien. Mêmes clés et arguments que `../fr/access.ts`. */
export const access: typeof reference = {
  list: "Che cosa può toccare ogni modulo",
  none: "Nessun modulo tocca le tue cartelle o i tuoi account.",
  readsAndWrites: "legge e scrive",
  removed: (module: string, what: string) => `${module} non tocca più «${what}»`,
  notRestored: "L’accesso non è stato ripristinato",
  notRevoked: "L’accesso non è stato revocato",
  grantsTitle: "Accessi concessi",
  grantsReadFailed: "Non è stato possibile leggere gli accessi concessi",
  grantsLoading: "Caricamento degli accessi…",
  foldersTitle: "Cartelle del computer",
  foldersReadFailed: "Non è stato possibile leggere le cartelle",
  noSpaceTitle: "Nessuno spazio di lavoro aperto",
  noSpaceDescription: "Gli accessi appartengono a uno spazio di lavoro: aprine uno dalla schermata iniziale di Alfred.",
};

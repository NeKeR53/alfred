import type { teamSync as reference } from "../fr/teamSync";

/** Libellés de la rubrique `teamSync` en italien. Mêmes clés et arguments que `../fr/teamSync.ts`. */
export const teamSync: typeof reference = {
  failed: (module: string) => `Condivisione di ${module} non riuscita`,
};

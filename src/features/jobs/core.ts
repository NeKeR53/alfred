/** Les appels de `jobs` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  jobsList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("jobs.list", ...args),
};

/** Nom choisi par l’appelant (commande qui dépend d’une donnée). */
export { invoke as callCore } from "../../lib/native";

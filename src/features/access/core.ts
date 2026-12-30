/** Les appels de `access` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  foldersGrant: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("folders.grant", ...args),
  foldersRevoke: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("folders.revoke", ...args),
};

/** Nom choisi par l’appelant (commande qui dépend d’une donnée). */
export { invoke as callCore } from "../../lib/native";

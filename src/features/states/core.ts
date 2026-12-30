/** Les appels de `states` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke } from "../../lib/native";

export const core = {
  statesFreshness: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("states.freshness", ...args),
  statesOverview: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("states.overview", ...args),
  statesSetMaxAge: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("states.setMaxAge", ...args),
};

/**
 * Scripts de Code Mode gardés comme fonctions (voir src-tauri/src/skills/kept_scripts.rs). Ceux que l’agent garde attendent
 * l’accord de l’utilisateur : la page Activité les montre « À valider ». Les exécutions (`alfred run`) sont au
 * Journal.
 */

export interface KeptScript {
  reference: string;
  module: string;
  moduleName: string;
  id: string;
  description: string;
  effect: "read" | "write";
  status: "toValidate" | "accepted";
  conversation: string;
  createdAt: string;
  /** Entrée de son premier test : celle de l’exécution d’origine. */
  input: Record<string, unknown>;
}

export interface ScriptsList {
  kept: KeptScript[];
  keepDays: number;
}

import { invoke } from "../../lib/native";

export const core = {
  functionsAcceptKept: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("functions.acceptKept", ...args),
  scriptsList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("scripts.list", ...args),
  scriptsRemove: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("scripts.remove", ...args),
};

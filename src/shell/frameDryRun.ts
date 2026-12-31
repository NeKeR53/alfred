/** Cadre d’essai de l’agent : ce qu’il lit, et ce qui est noté au lieu de partir. */

import type { FrameIdentity, Params } from "./frameIdentity";
import { useShell } from "./store";

/** Demandes sans effet, permises telles quelles à un cadre d’essai (`dryRun`). */
export const DRY_RUN_READS = new Set([
  "shell.context",
  "shell.state.get",
  "shell.search.declare",
  "shell.search.set",
  "shell.search.remove",
  "shell.summary.set",
  "shell.actions.set",
  "menu.sections",
  "menu.takeActions",
  "states.watch",
  "states.unwatch",
  "states.get",
  "states.subscribe",
  "states.unsubscribe",
  "db.query",
  "agents.list",
  "files.list",
  "files.get",
  "files.read",
  "files.readText",
  "files.dataUrl",
  "folders.list",
  "folders.get",
  "folders.entries",
  "folders.stat",
  "folders.readText",
  "folders.readFile",
  "git.repositories",
  "git.status",
  "git.branches",
  "git.tags",
  "git.log",
  "git.compare",
  "git.diff",
  "git.show",
  "history.list",
  "jobs.list",
  "jobs.get",
  "search.query",
  "semantic.search",
  "semantic.status",
  "vision.status",
  "clients.instances",
  "clients.params",
]);

/** Ce qu’un cadre d’essai a demandé sans que rien ne parte : écritures et gestes, puis notifications d’erreur. */
export interface DryRunRecord {
  intercepted: string[];
  errors: string[];
}

const dryRuns = new Map<string, DryRunRecord>();

export function dryRunOf(reference: string): DryRunRecord {
  let record = dryRuns.get(reference);
  if (!record) {
    record = { intercepted: [], errors: [] };
    dryRuns.set(reference, record);
  }
  return record;
}

/** Rend et oublie ce qu’a demandé le cadre d’essai de la page `reference`. */
export function takeDryRunRecord(reference: string): DryRunRecord {
  const record = dryRuns.get(reference) ?? { intercepted: [], errors: [] };
  dryRuns.delete(reference);
  return record;
}

/** Une lecture de fonction (`effect: "read"`) passe ; une écriture, ou une fonction sans effet déclaré, non. */
export function readsOnly(identity: FrameIdentity, params: Params): boolean {
  const name = String(params.function ?? "");
  const reference = name.includes("/") ? name : `${identity.module}/${name}`;
  return (
    useShell.getState().snapshot?.functions.find((declared) => declared.reference === reference)?.effect === "read"
  );
}

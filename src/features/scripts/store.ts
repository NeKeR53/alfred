/**
 * Store des scripts gardés : les exécutions de l’agent devenues des fonctions, dont celles qui attendent l’accord de
 * l’utilisateur. Les exécutions elles-mêmes sont au Journal (page Activité, Historique).
 */
import { invoke } from "../../lib/native";
import { createDomainStore } from "../../shell/domainStore";
import type { KeptScript, ScriptsList } from "./core";

export const keptStore = createDomainStore<KeptScript[]>({
  name: "scripts gardés",
  read: async () => (await invoke<ScriptsList | undefined>("scripts.list", { limit: 0 }))?.kept ?? [],
  events: ["space:changed"],
});

/** Accepter : le script passe « accepté » tout de suite, et revient en arrière si le cœur refuse. */
export async function acceptKept(script: KeptScript): Promise<void> {
  const rollback = keptStore.patch((kept) =>
    kept.map((other) => (other.reference === script.reference ? { ...other, status: "accepted" as const } : other)),
  );
  try {
    await invoke("functions.acceptKept", { reference: script.reference });
  } catch (failure) {
    rollback();
    throw failure;
  }
}

export async function removeKept(script: KeptScript): Promise<void> {
  const rollback = keptStore.patch((kept) => kept.filter((other) => other.reference !== script.reference));
  try {
    await invoke("scripts.remove", { reference: script.reference });
  } catch (failure) {
    rollback();
    throw failure;
  }
}

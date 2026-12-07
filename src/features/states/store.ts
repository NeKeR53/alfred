/**
 * Store des états rafraîchis : ce qui tourne dans le cœur (`states.overview`) et l’âge maximal de chaque état
 * déclaré (`states.freshness`). Le cœur prévient après chaque rafraîchissement (`states:refreshers`).
 */
import { invoke } from "../../lib/native";
import { createDomainStore } from "../../shell/domainStore";
import type { Freshness, Refresher } from "./model";

export interface StatesData {
  refreshers: Refresher[];
  freshness: Freshness[];
}

export const statesStore = createDomainStore<StatesData>({
  name: "états",
  read: async () => {
    const [overview, ages] = await Promise.all([
      invoke<{ refreshers: Refresher[] }>("states.overview"),
      invoke<{ states: Freshness[] }>("states.freshness"),
    ]);
    return { refreshers: overview?.refreshers ?? [], freshness: ages?.states ?? [] };
  },
  events: ["states:refreshers", "space:changed"],
});

/**
 * Change l’âge maximal d’un état (`null` : le défaut du fournisseur). La fraîcheur et la colonne des états suivis
 * changent tout de suite ; si le cœur refuse, elles reviennent en arrière et l’erreur remonte à l’appelant.
 */
export async function chooseMaxAge(state: string, seconds: number | null): Promise<void> {
  const rollback = statesStore.patch((data) => {
    const declared = data.freshness.find((row) => row.state === state);
    const applied = seconds ?? declared?.defaultMaxAge;
    return {
      freshness: data.freshness.map((row) => (row.state === state ? { ...row, maxAge: seconds } : row)),
      refreshers: data.refreshers.map((row) =>
        row.state === state && applied !== undefined ? { ...row, maxAge: applied } : row,
      ),
    };
  });
  try {
    const answer = await invoke<{ states: Freshness[] }>("states.setMaxAge", { name: state, seconds });
    const current = statesStore.useStore.getState().data;
    if (current) statesStore.set({ ...current, freshness: answer.states });
  } catch (failure) {
    rollback();
    throw failure;
  }
}

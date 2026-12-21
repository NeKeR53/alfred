/**
 * Questions `ask_user` qui attendent l’utilisateur (AP-6) : la conversation de chacune, dans la vue de la pastille
 * (`pill.state`, `src-tauri/src/pill`). Le menu de gauche en tire le nombre de questions de chaque agent. Seul ce store
 * lit cette vue dans la fenêtre principale ; il se relit à chaque `pill:state`, regroupé.
 *
 * Chemin de chargement : les entrées des agents s’affichent sans attendre ; le compte arrive avec la réponse. Une
 * lecture en panne garde le dernier compte connu (aucun compte avant la première réponse).
 */
import { invoke } from "../../lib/native";
import { createDomainStore } from "../../shell/domainStore";
import type { PillView } from "./api";

/** Une question en attente dans la pastille. */
export interface WaitingQuestion {
  id: string;
  conversation: string;
  question: string;
}

/** Agent nommé par une question posée pendant une automatisation, hors de son fil (AP-53) (`AGENT_TARGET` du cœur). */
export const threadTarget = (conversation: string) =>
  conversation.startsWith("agent:") ? conversation.slice("agent:".length) : undefined;

export const pillWaitingStore = createDomainStore<WaitingQuestion[]>({
  name: "pill-waiting",
  read: async () => {
    const view = await invoke<PillView | null>("pill.state");
    return view?.waiting ?? [];
  },
  events: ["pill:state"],
});

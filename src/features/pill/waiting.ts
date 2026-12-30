/**
 * La vue de la pastille (`pill.state`, `src-tauri/src/pill`), lue une fois pour toute la fenêtre. Le menu de gauche en
 * tire le nombre de questions `ask_user` de chaque agent (AP-6), la cloche son nombre (AP-130). Seul ce store la lit ;
 * il se relit à chaque `pill:state`, regroupé.
 *
 * Chemin de chargement : les entrées des agents s’affichent sans attendre ; le compte arrive avec la réponse. Une
 * lecture en panne garde le dernier compte connu (aucun compte avant la première réponse).
 */
import { invoke } from "../../lib/native";
import { createDomainStore } from "../../shell/domainStore";
import { CLOSED_VIEW, type PillView } from "./core";

/** Une question en attente dans la pastille. */
export interface WaitingQuestion {
  id: string;
  conversation: string;
  question: string;
}

/** Agent nommé par une question posée pendant une automatisation, hors de son fil (AP-53) (`AGENT_TARGET` du cœur). */
export const threadTarget = (conversation: string) =>
  conversation.startsWith("agent:") ? conversation.slice("agent:".length) : undefined;

export const pillViewStore = createDomainStore<PillView>({
  name: "pill-view",
  read: async () => (await invoke<PillView | null>("pill.state")) ?? CLOSED_VIEW,
  events: ["pill:state"],
});

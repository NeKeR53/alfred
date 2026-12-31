/**
 * Ouvrir le fil d’un agent (AP-15) : le menu, la palette, la page Agent, la pastille, les messages entre agents et les
 * automatisations d’un agent y écrivent tous. Le fil est trouvé (`thread`), sinon adopté (la conversation la plus
 * récente de l’agent), sinon créé avec le harnais de sa fiche et le mode d’Alfred (AP-68). Il suit ensuite sa
 * fiche (AP-135). Rien n’est supprimé ni archivé.
 */
import { useShell } from "../../shell/store";
import { ALFRED_AGENT, knownAgents, rosterStore } from "../roster/api";
import { cardAutonomy } from "./autonomy";
import type { Autonomy } from "./harness";
import { useAgents } from "./store";
import { threadOf } from "./thread";
import { alfredAutonomyIn, ensureThreadIn, type ThreadHint, threadNowIn } from "./threadSearch";

export type { ThreadHint } from "./threadSearch";

export const alfredAutonomy = (): Autonomy => alfredAutonomyIn(useAgents);

/** Le fil, quand il se trouve sans attendre (`threadNowIn`). */
export const threadNow = (agent?: string, hint?: ThreadHint) => threadNowIn(useAgents, agent, hint);

/** Identifiant du fil de `agent` (Alfred par défaut), trouvé, adopté ou créé. */
export const ensureThread = (agent?: string, hint?: ThreadHint) => ensureThreadIn(useAgents, agent, hint);

/**
 * Mode d’un passage de `agent` : celui de sa fiche (AP-100), sinon celui d’Alfred, sauf si l’utilisateur a limité le fil de l’agent (« Seulement dans son
 * dossier », « Accord à chaque action »). Personne ne répond pendant un passage : un accord à chaque action y devient
 * « Seulement dans son dossier ».
 */
export function runAutonomy(agent: string | null | undefined): Autonomy {
  const card = cardAutonomy(agent, knownAgents(rosterStore.useStore.getState().data));
  if (card) return card === "strict" ? "workspace" : card;
  const { headers } = useAgents.getState();
  const limit = agent && agent !== ALFRED_AGENT ? threadOf(headers, agent).thread?.autonomy : undefined;
  if (limit === "workspace" || limit === "strict") return "workspace";
  const mode = alfredAutonomy();
  return mode === "strict" ? "workspace" : mode;
}

/** Affiche le fil de `agent` dans la page Agent. */
export async function openThread(agent: string = ALFRED_AGENT): Promise<void> {
  useShell.getState().setView({ kind: "agent" });
  const id = await ensureThread(agent);
  await useAgents.getState().open(id);
}

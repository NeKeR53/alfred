/**
 * Ouvrir le fil d’un agent (AP-15) : le menu, la palette, la page Agent, la pastille, les messages entre agents et les
 * automatisations d’un agent y écrivent tous. Le fil est trouvé (`thread`), sinon adopté (la conversation la plus
 * récente de l’agent), sinon créé avec le harnais de sa fiche et le mode d’Alfred (AP-68). Il suit ensuite sa
 * fiche (AP-135). Rien n’est supprimé ni archivé.
 */
import { useShell } from "../../shell/store";
import { ALFRED_AGENT, BUILDER_AGENT, knownAgents, rosterStore } from "../roster/store";
import { cardAutonomy } from "./autonomy";
import { cardSettingsOf } from "./cardSettings";
import type { Autonomy, Provider } from "./harness";
import { useAgents } from "./store";
import { threadOf } from "./thread";

/** Un fil en cours de recherche par agent : deux appels simultanés (pastille et menu) ne créent pas deux fils. */
const pending = new Map<string, Promise<string>>();

/** Ce que l’appelant sait déjà de l’agent (message entre agents), quand sa fiche n’est pas encore lue. */
export interface ThreadHint {
  name?: string;
  provider?: Provider | null;
  model?: string | null;
  effort?: string | null;
}

/**
 * Mode d’Alfred, donc de tout agent, de ses délégués et de ses passages (AP-68) : celui de son fil, sinon celui d’une
 * conversation neuve. Une limite posée sur le seul fil d’Alfred ne vaut pas pour les autres. Même règle dans le cœur
 * (`agent_roster::default_autonomy`).
 */
export function alfredAutonomy(): Autonomy {
  const { headers, defaults } = useAgents.getState();
  const mode = threadOf(headers, ALFRED_AGENT).thread?.autonomy;
  return mode === "ask" || mode === "auto" ? mode : defaults.autonomy;
}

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

/** Crée le fil de `agent`, avec le harnais de sa fiche et le mode d’Alfred. */
function createThread(agent: string, hint: ThreadHint): string {
  const card = knownAgents(rosterStore.useStore.getState().data).find((known) => known.id === agent);
  const name =
    card?.name ?? hint.name ?? (agent === BUILDER_AGENT ? "Builder" : agent === ALFRED_AGENT ? "Alfred" : agent);
  const harness = card?.provider ? card : hint.provider ? hint : undefined;
  return useAgents.getState().create({
    agent,
    thread: true,
    title: name,
    ...(harness?.provider
      ? { provider: harness.provider, model: harness.model ?? undefined, effort: harness.effort ?? undefined }
      : {}),
    ...(card && !card.builtIn ? { card: cardSettingsOf(card) } : {}),
    autonomy: agent === ALFRED_AGENT ? undefined : alfredAutonomy(),
  }).id;
}

/**
 * Le fil, quand il se trouve sans attendre (liste lue) : le fil marqué, ou un fil neuf si l’agent n’a aucune
 * conversation. `undefined` quand il faut attendre : liste pas encore lue, ou conversation à adopter à charger.
 */
export function threadNow(agent: string = ALFRED_AGENT, hint: ThreadHint = {}): string | undefined {
  if (!useAgents.getState().ready || pending.has(agent)) return undefined;
  const { thread, adopt } = threadOf(useAgents.getState().headers, agent);
  if (thread) return thread.id;
  return adopt ? undefined : createThread(agent, hint);
}

async function findOrCreate(agent: string, hint: ThreadHint): Promise<string> {
  if (!useAgents.getState().ready) await useAgents.getState().load();
  const { thread, adopt } = threadOf(useAgents.getState().headers, agent);
  if (thread) return thread.id;
  if (adopt) {
    // Chargée d’abord : seule une conversation chargée se modifie et s’enregistre.
    await useAgents.getState().ensureLoaded(adopt.id);
    if (useAgents.getState().loaded[adopt.id]) {
      useAgents.getState().update(adopt.id, { thread: true });
      return adopt.id;
    }
  }
  return createThread(agent, hint);
}

/** Identifiant du fil de `agent` (Alfred par défaut), trouvé, adopté ou créé. */
export function ensureThread(agent: string = ALFRED_AGENT, hint: ThreadHint = {}): Promise<string> {
  const known = pending.get(agent);
  if (known) return known;
  // La fiche appliquée avant de rendre le fil : une mission le déclare avec son modèle (AP-135).
  const search = findOrCreate(agent, hint)
    .then(async (id) => {
      await useAgents.getState().followCard(agent);
      return id;
    })
    .finally(() => pending.delete(agent));
  pending.set(agent, search);
  return search;
}

/** Affiche le fil de `agent` dans la page Agent. */
export async function openThread(agent: string = ALFRED_AGENT): Promise<void> {
  useShell.getState().setView({ kind: "agent" });
  const id = await ensureThread(agent);
  await useAgents.getState().open(id);
}

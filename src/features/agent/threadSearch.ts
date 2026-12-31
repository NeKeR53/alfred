/**
 * Trouver, adopter ou créer le fil d’un agent (AP-15), dans le magasin reçu : ce que le magasin lance (délégation,
 * messages entre agents) s’en sert sans le citer. Le reste passe par `threadActions.ts`.
 */
import { ALFRED_AGENT, BUILDER_AGENT, knownAgents, rosterStore } from "../roster/api";
import { cardSettingsOf } from "./cardSettings";
import type { Autonomy, Provider } from "./harness";
import type { AgentStore } from "./storeTypes";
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
export function alfredAutonomyIn(agents: AgentStore): Autonomy {
  const { headers, defaults } = agents.getState();
  const mode = threadOf(headers, ALFRED_AGENT).thread?.autonomy;
  return mode === "ask" || mode === "auto" ? mode : defaults.autonomy;
}

/** Crée le fil de `agent`, avec le harnais de sa fiche et le mode d’Alfred. */
function createThread(agents: AgentStore, agent: string, hint: ThreadHint): string {
  const card = knownAgents(rosterStore.useStore.getState().data).find((known) => known.id === agent);
  const name =
    card?.name ?? hint.name ?? (agent === BUILDER_AGENT ? "Builder" : agent === ALFRED_AGENT ? "Alfred" : agent);
  const harness = card?.provider ? card : hint.provider ? hint : undefined;
  return agents.getState().create({
    agent,
    thread: true,
    title: name,
    ...(harness?.provider
      ? { provider: harness.provider, model: harness.model ?? undefined, effort: harness.effort ?? undefined }
      : {}),
    ...(card && !card.builtIn ? { card: cardSettingsOf(card) } : {}),
    autonomy: agent === ALFRED_AGENT ? undefined : alfredAutonomyIn(agents),
  }).id;
}

/**
 * Le fil, quand il se trouve sans attendre (liste lue) : le fil marqué, ou un fil neuf si l’agent n’a aucune
 * conversation. `undefined` quand il faut attendre : liste pas encore lue, ou conversation à adopter à charger.
 */
export function threadNowIn(
  agents: AgentStore,
  agent: string = ALFRED_AGENT,
  hint: ThreadHint = {},
): string | undefined {
  if (!agents.getState().ready || pending.has(agent)) return undefined;
  const { thread, adopt } = threadOf(agents.getState().headers, agent);
  if (thread) return thread.id;
  return adopt ? undefined : createThread(agents, agent, hint);
}

async function findOrCreate(agents: AgentStore, agent: string, hint: ThreadHint): Promise<string> {
  if (!agents.getState().ready) await agents.getState().load();
  const { thread, adopt } = threadOf(agents.getState().headers, agent);
  if (thread) return thread.id;
  if (adopt) {
    // Chargée d’abord : seule une conversation chargée se modifie et s’enregistre.
    await agents.getState().ensureLoaded(adopt.id);
    if (agents.getState().loaded[adopt.id]) {
      agents.getState().update(adopt.id, { thread: true });
      return adopt.id;
    }
  }
  return createThread(agents, agent, hint);
}

/** Identifiant du fil de `agent` (Alfred par défaut), trouvé, adopté ou créé. */
export function ensureThreadIn(
  agents: AgentStore,
  agent: string = ALFRED_AGENT,
  hint: ThreadHint = {},
): Promise<string> {
  const known = pending.get(agent);
  if (known) return known;
  // La fiche appliquée avant de rendre le fil : une mission le déclare avec son modèle (AP-135).
  const search = findOrCreate(agents, agent, hint)
    .then(async (id) => {
      await agents.getState().followCard(agent);
      return id;
    })
    .finally(() => pending.delete(agent));
  pending.set(agent, search);
  return search;
}

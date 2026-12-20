/**
 * Capacités d’Alfred qu’une fiche d’agent peut cocher (AP-14, docs/agents-et-pastille.md) : tirées du catalogue des
 * fonctionnalités (`features.json`), la seule source, que le cœur lit aussi (`agent_capabilities.rs`). Une capacité
 * `always` (mémoire, agents) est à tout agent et n’a pas de case ; une capacité `default` est cochée d’office.
 */
import catalog from "../modules/page/creation/features.json";

interface CatalogFeature {
  id: string;
  agent?: { tools: string[]; default?: boolean; always?: boolean };
}

const features = catalog.features as CatalogFeature[];

/** Capacités à cocher, dans l’ordre du catalogue. */
export const AGENT_CAPABILITIES: readonly string[] = features
  .filter((feature) => feature.agent && !feature.agent.always)
  .map((feature) => feature.id);

/** Capacités d’une nouvelle fiche, et d’une fiche écrite avant AP-14. */
export const DEFAULT_CAPABILITIES: readonly string[] = features
  .filter((feature) => feature.agent?.default && !feature.agent.always)
  .map((feature) => feature.id);

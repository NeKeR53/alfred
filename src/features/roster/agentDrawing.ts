/**
 * Le dessin d’une icône d’agent (AP-164) : ce que le cœur lit dans un SVG d’une seule couleur (`agent_glyph.rs`,
 * `glyph` de `roster.list`). Un agent qui en a un se montre comme avec une icône de la liste : à la couleur du texte ou
 * à sa teinte, jamais comme un logo. Sans React : la pastille le charge avec ses agents.
 */
export interface AgentDrawing {
  viewBox: string;
  /** Formes et attributs SVG (`stroke-width`…), d’une liste fermée par le cœur. */
  nodes: [string, Record<string, string>][];
}

/** Retire l’image d’un agent qui a un dessin : partout, `iconUrl` reste un logo à garder dans ses couleurs. */
export function withDrawing<T extends { iconUrl?: string | null; glyph?: AgentDrawing | null }>(agent: T): T {
  if (!agent.glyph) return agent;
  const { iconUrl: _, ...rest } = agent;
  return rest as T;
}

/**
 * Les icônes Lucide pour un agent (AP-164) : hors de la liste d’`agentIcons.json`, l’une d’elles se range comme un
 * dessin, envoyé au cœur en SVG ; la pastille la montre ainsi sans charger tout Lucide. Chargé avec la fiche et son
 * panneau seulement : la pastille ne l’importe pas.
 */
import { icons } from "lucide-react";
import type { ReactElement } from "react";
import type { AgentDrawing } from "./agentDrawing";
import extraIcons from "./extraIcons.json";

/** Dessins absents de la version de Lucide installée. */
const EXTRA = extraIcons as unknown as Record<string, AgentDrawing["nodes"]>;

type Drawn = { iconNode: [string, Record<string, string>][] };

const pascal = (name: string) =>
  name
    .split("-")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("");

export function libraryDrawing(name: string): AgentDrawing | null {
  const extra = EXTRA[name];
  if (extra) return { viewBox: "0 0 24 24", nodes: extra };
  // L’élément qu’une icône de lucide-react rendrait porte ses formes.
  const icon = (icons as Record<string, unknown>)[pascal(name)] as
    | { render: (props: object, ref: null) => ReactElement<Drawn> }
    | undefined;
  if (!icon) return null;
  const nodes = icon.render({}, null).props.iconNode.map(([tag, { key: _, ...attributes }]) => {
    return [tag, attributes] as AgentDrawing["nodes"][number];
  });
  return { viewBox: "0 0 24 24", nodes };
}

/** Le même SVG que `set_agent_icon` écrit (`agent_roster/glyph.rs`), en adresse `data:`. */
export function drawingData({ viewBox, nodes }: AgentDrawing): string {
  const shapes = nodes
    .map(([tag, attributes]) => {
      const written = Object.entries(attributes).map(([name, value]) => ` ${name}="${value}"`);
      return `<${tag}${written.join("")}/>`;
    })
    .join("");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="${viewBox}" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${shapes}</svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
}

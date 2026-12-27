/**
 * Icône d’un agent dans la fenêtre principale (D-722) : son logo ou son image (adresse `data:` donnée par le cœur,
 * `iconUrl` de `roster.list`), comme le logo d’une entrée du menu ; sinon l’icône de son métier. À part de
 * `agentIcon.tsx` : la pastille n’en a pas besoin (son avatar prend le logo de socle-ui) et ne charge pas tout Lucide.
 */
import { SectionIcon } from "../../shell/icons";
import type { AgentDrawing } from "./agentDrawing";
import { AgentIcon } from "./agentIcon";

export function AgentLogoIcon({
  id,
  icon,
  iconUrl,
  glyph,
  size,
}: {
  id: string;
  icon?: string | null;
  iconUrl?: string | null;
  glyph?: AgentDrawing | null;
  size: number;
}) {
  if (iconUrl && !glyph) return <SectionIcon section={{ iconUrl, icon: null }} size={size} />;
  return <AgentIcon id={id} icon={icon} glyph={glyph} size={size} />;
}

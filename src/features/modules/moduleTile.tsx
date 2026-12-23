/** Tuile d’un module dans les Réglages : la même dans la liste et sur sa page. */
import { Package } from "lucide-react";
import type { ReactNode } from "react";
import type { Hue } from "socle-ui";
import type { ResolvedSection } from "../../lib/types";
import { isImageIcon, listIcon, NamedIcon } from "../../shell/icons";

const TILE_HUES: readonly Hue[] = ["blue", "orange", "teal", "violet", "green", "pink", "red", "steel"];

/** Teinte de la tuile d’un module : la couleur de sa section si c’est une teinte du socle, sinon une teinte stable. */
export function moduleHue(id: string, color?: string | null): Hue {
  if (color && (TILE_HUES as readonly string[]).includes(color)) return color as Hue;
  let sum = 0;
  for (const char of id) sum = (sum + char.charCodeAt(0)) % TILE_HUES.length;
  return TILE_HUES[sum] as Hue;
}

/** Icône de la première section du module (nom Lucide), sinon un paquet, et sa teinte. */
export function moduleTile(
  id: string,
  sections: readonly ResolvedSection[] | undefined,
): { icon: ReactNode; hue: Hue } {
  const section = sections?.find((candidate) => candidate.module === id);
  return {
    icon: section?.icon && !isImageIcon(section.icon) ? <NamedIcon name={section.icon} size={16} /> : listIcon(Package),
    hue: moduleHue(id, section?.color),
  };
}

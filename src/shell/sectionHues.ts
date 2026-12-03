/**
 * Teinte de chaque section du menu (Socle, D-466) : celle que porte la section, sinon une teinte stable tirée de son
 * identifiant. Les sections sans couleur évitent les teintes déjà prises tant qu’il en reste ; l’ordre du menu ne
 * compte pas, donc déplacer une section ne change aucune couleur. Les copies d’une section par compte partagent la sienne.
 */
import { type ResolvedSection, SECTION_COLORS, type SectionColor } from "../lib/types";

type Colored = Pick<ResolvedSection, "id" | "color" | "instanceOf">;

const isColor = (value: string | null): value is SectionColor =>
  (SECTION_COLORS as readonly (string | null)[]).includes(value);

const keyOf = (section: Colored) => section.instanceOf ?? section.id;

function preferred(key: string): number {
  let hash = 0;
  for (const char of key) hash = (hash * 31 + (char.codePointAt(0) ?? 0)) >>> 0;
  return hash % SECTION_COLORS.length;
}

export function sectionHues(sections: readonly Colored[]): (section: Colored) => SectionColor {
  const hues = new Map<string, SectionColor>();
  for (const section of sections) if (isColor(section.color)) hues.set(keyOf(section), section.color);
  const taken = new Set(hues.values());
  const missing = [...new Set(sections.map(keyOf))].filter((key) => !hues.has(key)).sort();
  for (const key of missing) {
    const start = preferred(key);
    const order = SECTION_COLORS.map((_, step) => SECTION_COLORS[(start + step) % SECTION_COLORS.length]);
    const hue = order.find((candidate) => !taken.has(candidate)) ?? order[0];
    hues.set(key, hue);
    taken.add(hue);
  }
  return (section) => hues.get(keyOf(section)) ?? SECTION_COLORS[preferred(keyOf(section))];
}

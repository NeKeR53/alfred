/**
 * Le seul moteur de recherche d’icônes Lucide : par leur nom (menu, « Ajouter une page »), et, quand on lui donne leurs
 * mots (`iconWords.json`, chargé avec le panneau d’icône d’un agent seulement), en français, sans accent ni majuscule,
 * au singulier comme au pluriel (AP-164).
 */

/** Nom → [mots du nom, mots des étiquettes], sans accent ni majuscule. */
export type IconWords = Record<string, readonly string[]>;

const fold = (text: string) =>
  text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();
const stem = (word: string) => (word.length > 3 ? word.replace(/[sx]$/, "") : word);
export const searchWords = (text: string) =>
  fold(text)
    .split(/[^a-z0-9]+/)
    .filter(Boolean)
    .map(stem);

const indexed = new WeakMap<IconWords, Map<string, [string[], string[]]>>();

function indexOf(words: IconWords) {
  let known = indexed.get(words);
  if (!known) {
    const stems = (text = "") => text.split(" ").map(stem);
    known = new Map(Object.entries(words).map(([name, [own, tags]]) => [name, [stems(own), stems(tags)]]));
    indexed.set(words, known);
  }
  return known;
}

/** Ce que vaut un mot cherché pour une icône : entier avant début, son nom avant ses étiquettes. */
function weight(token: string, own: readonly string[], tags: readonly string[]): number {
  if (own.includes(token)) return 8;
  if (tags.includes(token)) return 4;
  if (token.length < 2) return 0;
  if (own.some((word) => word.startsWith(token))) return 2;
  return tags.some((word) => word.startsWith(token)) ? 1 : 0;
}

/** Icônes qui répondent à `query`, les plus proches d’abord ; sans `words`, celles dont le nom la contient. */
export function searchIcons(query: string, names: readonly string[], words?: IconWords): string[] {
  const written = query.trim().toLowerCase().replace(/\s+/g, "-");
  if (!words) return names.filter((name) => name.includes(written));
  const tokens = searchWords(query);
  if (!tokens.length) return [];
  const index = indexOf(words);
  const found: [number, string][] = [];
  for (const name of names) {
    const [own, tags] = index.get(name) ?? [[], []];
    const scores = tokens.map((token) => weight(token, own, tags));
    if (scores.includes(0)) continue;
    found.push([scores.reduce((sum, score) => sum + score, name === written ? 100 : 0), name]);
  }
  return found
    .sort(([a, one], [b, other]) => b - a || one.length - other.length || one.localeCompare(other))
    .map(([, name]) => name);
}

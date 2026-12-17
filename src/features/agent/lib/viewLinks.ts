/**
 * Liens vers une vue de conversation, écrits par l’agent dans ses messages : `[Bilan T4](<vue:module/vue#clé {"…"}>)`.
 * La clé (facultative) et les données sont celles de `alfred view open`. Un clic ouvre l’onglet de l’élément à droite.
 */
export interface ViewLink {
  view: string;
  key?: string;
  /** Absentes : l’onglet déjà ouvert sous cette clé garde les siennes. */
  data?: Record<string, unknown>;
}

/**
 * Libellé, puis cible entre chevrons ou nue. Sans chevrons, le JSON peut contenir des espaces et des parenthèses : le
 * Markdown ne le lirait pas, un agent l’écrit pourtant.
 */
export const VIEW_LINK =
  /(?<!!)\[((?:[^\]\\\n]|\\.)*)\]\(\s*(?:<\s*(vue:[^>\n]*)>|(vue:[^\s){<>]+(?:\s*\{[^\n]*?\})?))\s*\)/g;

/** Lien de vue encore en cours d’écriture, en fin de texte. */
const UNFINISHED_VIEW_LINK = /\[((?:[^\]\\\n]|\\.)*)\]\(\s*<?\s*vue:[^\n]*$/;

/** Lien en cours d’écriture, dont la cible n’est pas encore connue ou vise une vue. */
const UNFINISHED_LINK = /\[[^\]\n]*(?:\](?:\(\s*<?\s*(?:v|vu|vue|vue:[^\n]*)?)?)?$/;

/** Ancre que le Markdown garde telle quelle, comme celle des fichiers (`agentFileLinks.ts`). */
const HREF = "#vue:";

const labelText = (label: string) => label.replace(/\\(.)|[*_`]/g, "$1").trim();

/** Adresse du lien posé dans le Markdown ; le libellé y est gardé, il donne son titre à l’onglet. */
export function viewHref(label: string, target: string): string {
  const encoded = encodeURIComponent(JSON.stringify([labelText(label), target]));
  return `${HREF}${encoded.replace(/\(/g, "%28").replace(/\)/g, "%29")}`;
}

function decoded(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

/** Lit `vue:module/vue#clé {données}` ; une cible mal écrite est une erreur. */
export function parseViewTarget(target: string): ViewLink {
  // Cible encodée comme une adresse web : lue aussi.
  const text = !target.includes("{") && /%7b/i.test(target) ? decoded(target) : target;
  const match = /^vue:([^\s/#{]+\/[^\s/#{]+)(?:#([^{]*))?\s*(\{[\s\S]*\})?\s*$/.exec(text.trim());
  if (!match) throw new Error(`Cible illisible : ${target}`);
  const [, view, rawKey, json] = match;
  const key = rawKey ? decoded(rawKey.trim()) : "";
  return {
    view,
    ...(key ? { key } : {}),
    ...(json ? { data: JSON.parse(json) as Record<string, unknown> } : {}),
  };
}

export const isViewLink = (href: string) => href.startsWith(HREF);

/** Titre et cible d’un lien posé par `viewHref` ; une cible mal écrite est une erreur. */
export function viewFromLink(href: string): { title: string; link: ViewLink } {
  const [title, target] = JSON.parse(decodeURIComponent(href.slice(HREF.length))) as [string, string];
  return { title, link: parseViewTarget(target) };
}

/** Remplace un lien de vue inachevé, en fin de texte, par son libellé : la cible ne s’affiche pas pendant l’écriture. */
export function hideUnfinishedViewLink(text: string): string {
  return text.replace(UNFINISHED_VIEW_LINK, "$1");
}

/** Même longueur, liens de vue et lien en cours d’écriture neutralisés : leur contenu ne finit pas une phrase. */
export function maskViewLinks(text: string): string {
  const mask = (match: string) => "x".repeat(match.length);
  return text.replace(VIEW_LINK, mask).replace(UNFINISHED_LINK, mask);
}

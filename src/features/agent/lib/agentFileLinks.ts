import { hideUnfinishedViewLink, VIEW_LINK, viewHref } from "./viewLinks";

/** Les chemins affichés dans une conversation restent limités à des références de fichiers. */
export function isAgentFileReference(value: string): boolean {
  const text = value.trim();
  if (!text || [...text].some((character) => character.charCodeAt(0) < 32)) return false;
  if (/^file:\/\//i.test(text)) return true;
  if (/^(?:[a-z][a-z0-9+.-]*:|\/\/)/i.test(text) && !/^[a-z]:[\\/]/i.test(text)) return false;
  const path = text.replace(/#L\d+(?:-L?\d+)?$/i, "").replace(/(?::\d+){1,2}$/, "");
  return /\.[a-z0-9]{1,12}$/i.test(path);
}

export function normalizeAgentFileReference(value: string): string {
  if (/^file:\/\//i.test(value)) return value;
  const withoutAnchor = value.replace(/#L\d+(?:-L?\d+)?$/i, "");
  try {
    return decodeURIComponent(withoutAnchor);
  } catch {
    return withoutAnchor;
  }
}

/** Début d’une image Markdown, jusqu’à la parenthèse de son adresse. */
const IMAGE_START = String.raw`!\[(?:[^\]\\\n]|\\.)*\]\(`;

/**
 * Adresse d’une image Markdown, telle que l’agent l’a voulue. Un chemin Windows garde ses `\`, même devant un signe
 * (`C:\_photos`) ; écrit avec des `\` doublés, il est réduit. Ailleurs, `\` échappe un signe, comme en Markdown.
 */
function imageAddress(raw: string): string {
  const drive = /^(?:file:\/{2,3})?[a-z]:[\\/]/i.test(raw);
  if (!drive && !raw.startsWith("\\\\")) return raw.replace(/\\([!-/:-@[-`{-~])/g, "$1");
  const doubled = (drive || raw.startsWith("\\\\\\\\")) && !raw.replaceAll("\\\\", "").includes("\\");
  return doubled ? raw.replaceAll("\\\\", "\\") : raw;
}

/**
 * Lit l’adresse d’une image Markdown à partir de sa parenthèse ouvrante. Le Markdown refuse une espace hors de `<…>` ;
 * un agent en écrit pourtant dans un chemin. L’adresse finit ici à la parenthèse qui ferme l’image, sur la même ligne.
 */
function readImageTarget(text: string, start: number): { target: string; title: string; end: number } | undefined {
  // Une image en ligne (`data:`) peut être très longue, sans espace ni parenthèse : lue d’un trait.
  const whole = /[ \t]*(?:<([^<>\n]*)>|(data:[^\s()<>]*))([ \t]+(?:"[^"\n]*"|'[^'\n]*'))?[ \t]*\)/iy;
  whole.lastIndex = start;
  const simple = whole.exec(text);
  if (simple)
    return { target: imageAddress((simple[1] ?? simple[2]).trim()), title: simple[3] ?? "", end: whole.lastIndex };
  let depth = 0;
  for (let index = start; index < text.length && text[index] !== "\n"; index += 1) {
    if (text[index] === "(") depth += 1;
    else if (text[index] === ")" && depth > 0) depth -= 1;
    else if (text[index] === ")") {
      const inner = text.slice(start, index);
      const title = /[ \t]+(?:"[^"]*"|'[^']*')[ \t]*$/.exec(inner)?.[0] ?? "";
      const target = inner.slice(0, inner.length - title.length).trim();
      return { target: imageAddress(target), title: title.trimEnd(), end: index + 1 };
    }
  }
  return undefined;
}

/** Remplace chaque image Markdown d’un texte par ce que rend `replace`, qui reçoit son adresse, sa place et son texte. */
export function replaceMarkdownImages(
  text: string,
  replace: (target: string, index: number, image: string) => string,
): string {
  const start = new RegExp(IMAGE_START, "g");
  let result = "";
  let offset = 0;
  for (let match = start.exec(text); match; match = start.exec(text)) {
    const read = readImageTarget(text, start.lastIndex);
    if (!read) continue;
    result += text.slice(offset, match.index) + replace(read.target, match.index, text.slice(match.index, read.end));
    offset = read.end;
    start.lastIndex = read.end;
  }
  return result + text.slice(offset);
}

const codeFence = /```[\s\S]*?```/g;
const markdownLinkTarget = /\]\(\s*(<[^>\n]+>|[^\s)]+)(?:\s+"[^"]*")?\s*\)/g;
const inlineCode = /`([^`\n]+)`/g;

/**
 * Chemins de fichiers cités dans le texte d’un agent, dans l’ordre et sans doublon. La cible d’un lien Markdown et un
 * code inline sont repris en entier, espaces et encodage compris ; dans le texte libre, un chemin s’arrête au premier
 * espace. Un `~` est admis dans un dossier, comme dans les noms courts de Windows (`ALEXAN~1`). `extensions` est une alternative d’extensions pour une expression régulière, par exemple `pdf|docx`.
 */
export function citedLocalPaths(content: string, extensions: string): string[] {
  // Tout chemin retenu finit par l’une des extensions : sans aucune dans le texte, rien à chercher. Les expressions
  // ci-dessous coûtent cher sur un long message, relu à chaque montage dans le relevé (D-699 de socle-ui).
  if (!new RegExp(`\\.(?:${extensions})`, "i").test(content)) return [];
  const explicit = new RegExp(`\\.(?:${extensions})(?:#L\\d+(?:-L?\\d+)?|(?::\\d+){1,2})?$`, "i");
  const found: { index: number; reference: string }[] = [];
  const keep = (index: number, reference: string) => {
    if (isAgentFileReference(reference) && explicit.test(reference)) found.push({ index, reference });
  };
  const blank = (match: string) => " ".repeat(match.length);
  let text = replaceMarkdownImages(content.replace(codeFence, blank), (target, index, image) => {
    keep(index, target);
    return blank(image);
  }).replace(markdownLinkTarget, (match, target: string, index: number) => {
    keep(index, target.replace(/^<|>$/g, "").trim());
    return blank(match);
  });
  text = text.replace(inlineCode, (match, code: string, index: number) => {
    const reference = code.trim();
    if (!(isAgentFileReference(reference) && explicit.test(reference))) return match;
    keep(index, reference);
    return blank(match);
  });
  const plain = new RegExp(
    `(?<![\\p{L}\\p{N}_:/~\\\\])(?:file://\\S+|(?:[A-Za-z]:[\\\\/]|~?/|\\.{1,2}/)?(?:[\\p{L}\\p{N}_@+.~-]+[\\\\/])*[\\p{L}\\p{N}_@+-][\\p{L}\\p{N}_@+.-]*\\.(?:${extensions}))`,
    "giu",
  );
  for (const match of text.matchAll(plain)) keep(match.index, match[0].replace(/[`*_)\].,;:!?]+$/, ""));
  return [...new Set(found.sort((left, right) => left.index - right.index).map(({ reference }) => reference))];
}

/** Préfixe des liens de fichier : une ancre, que le Markdown garde telle quelle, même pour un chemin Windows (`C:\\`). */
const FILE_LINK = "#fichier:";

const fileLink = (path: string) => `${FILE_LINK}${encodeURIComponent(path)}`;

/**
 * Préfixe d’une image locale ou en ligne (`data:`). Le Markdown vide toute adresse dont le schéma n’est pas web : il
 * prend le `C:` d’un chemin Windows, `file:` et `data:` pour des schémas interdits. Une ancre passe telle quelle.
 */
const IMAGE_LINK = "#image:";

/** Adresse à donner au Markdown pour une image locale ou en ligne ; `undefined` : elle reste comme elle est écrite. */
function imageLink(target: string): string | undefined {
  // Le base64 n’a rien à encoder : l’encoder allongerait beaucoup le texte.
  if (/^data:image\/[a-z0-9.+-]+;base64,[a-z0-9+/=]*$/i.test(target)) return `${IMAGE_LINK}${target}`;
  if (!isAgentFileReference(target)) return undefined;
  return `${IMAGE_LINK}${encodeURIComponent(target).replace(/\(/g, "%28").replace(/\)/g, "%29")}`;
}

/** Adresse d’une image telle que l’agent l’a écrite, posée par `linkAgentFiles` ou non. */
export function imageFromLink(src: string): string {
  if (!src.startsWith(IMAGE_LINK)) return src;
  const address = src.slice(IMAGE_LINK.length);
  try {
    return decodeURIComponent(address);
  } catch {
    return address;
  }
}

/** Chemin d’un lien posé par `linkAgentFiles`, ou d’un lien Markdown qui vise déjà un fichier. */
export function fileFromLink(href: string): string | undefined {
  if (href.startsWith(FILE_LINK)) {
    try {
      return decodeURIComponent(href.slice(FILE_LINK.length));
    } catch {
      return undefined;
    }
  }
  return isAgentFileReference(href) ? href : undefined;
}

const filePattern =
  /(?<![\p{L}\p{N}_:/~])(?:[A-Za-z]:[\\/]|~?\/|\.{1,2}\/)?(?:[\p{L}\p{N}_@+.-]+[\\/])*[\p{L}\p{N}_@+-][\p{L}\p{N}_@+.-]*\.(?:md|txt|tsx?|jsx?|css|html?|json|ya?ml|toml|rs|py|java|kt|cs|go|sh|ps1|sql|xml|csv|pdf|png|jpe?g|svg|lock)(?::\d+(?::\d+)?)?/giu;

/** Lien Markdown, code inline, lien automatique `<…>`, adresse web : laissés tels quels, sauf leur cible. */
const markdownPart =
  /\[(?!!\[)((?:[^\]\\\n]|\\.)*)\]\(\s*(<[^>\n]*>|[^\s)]*)((?:\s+"[^"]*")?\s*)\)|(?<ticks>`+)([^`][\s\S]*?)\k<ticks>(?!`)|<[^>\n]+>|\b(?:https?:\/\/|mailto:|www\.)\S+/g;

/** Les images d’abord, puis les liens de vue : leur cible peut contenir des espaces et des parenthèses. */
const protectedPart = new RegExp(`(${IMAGE_START})|${VIEW_LINK.source}|${markdownPart.source}`, "g");

const escapeLabel = (text: string) => text.replace(/[\\`*_[\]<>]/g, (character) => `\\${character}`);

function linkPlainText(text: string): string {
  return text.replace(filePattern, (match) => `[${escapeLabel(match)}](${fileLink(match)})`);
}

function linkSegment(text: string, views: boolean): string {
  let result = "";
  let offset = 0;
  protectedPart.lastIndex = 0;
  for (let match = protectedPart.exec(text); match; match = protectedPart.exec(text)) {
    result += linkPlainText(text.slice(offset, match.index));
    offset = match.index + match[0].length;
    const [whole, image, viewLabel, bracketed, bare, label, target, title, ticks, code] = match;
    const view = bracketed ?? bare;
    if (image) {
      const read = readImageTarget(text, offset);
      const address = read && imageLink(read.target);
      if (read) protectedPart.lastIndex = offset = read.end;
      result += read && address ? `${image}${address}${read.title})` : text.slice(match.index, offset);
    } else if (view !== undefined) result += views ? `[${viewLabel}](${viewHref(viewLabel, view)})` : viewLabel;
    else if (target !== undefined) {
      const destination = target.replace(/^<|>$/g, "").trim();
      result += isAgentFileReference(destination) ? `[${label}](${fileLink(destination)}${title})` : whole;
    } else if (ticks && code !== undefined && isAgentFileReference(code.trim())) {
      result += `[${whole}](${fileLink(code.trim())})`;
    } else result += whole;
  }
  return result + linkPlainText(hideUnfinishedViewLink(text.slice(offset)));
}

/**
 * Relie les noms de fichiers écrits en texte ou en code inline, et les liens Markdown qui visent un fichier, sans
 * modifier les blocs de code ni les autres liens. Une image locale ou en ligne reçoit une adresse que le Markdown
 * garde, relue par `imageFromLink`. Le lien posé se lit avec `fileFromLink`. Un lien de vue devient un
 * lien lu par `viewFromLink` ; sans `views` (rien ne peut l’ouvrir ici), il se réduit à son libellé.
 */
export function linkAgentFiles(markdown: string, { views = false }: { views?: boolean } = {}): string {
  const fence = /^( {0,3})(`{3,}|~{3,})[^\n]*\n[\s\S]*?(?:\n\1?\2[`~]*[ \t]*(?=\n|$)|$)/gm;
  let result = "";
  let offset = 0;
  for (const match of markdown.matchAll(fence)) {
    result += linkSegment(markdown.slice(offset, match.index), views);
    result += match[0];
    offset = match.index + match[0].length;
  }
  return result + linkSegment(markdown.slice(offset), views);
}

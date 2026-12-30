/**
 * La lecture des signes de mise en forme (AP-183) : ce qu’un agent écrit en Markdown devient un texte propre, et les
 * endroits en gras, en italique ou en code. Tout ce qui se montre passe par ici ; le cœur a la même lecture pour la voix
 * et le système (`src-tauri/src/kernel/inline_text.rs`). Les deux se vérifient sur le même tableau, `inlineText.cases.json`.
 *
 * Un signe ouvert jamais fermé (texte coupé) disparaît. `2 * 3`, `a_b_c`, un chemin, une adresse et le contenu d’un code
 * restent tels quels.
 */
export type MarkKind = "strong" | "em" | "code";

export interface Mark {
  from: number;
  to: number;
  kind: MarkKind;
}

export interface Inline {
  text: string;
  marks: Mark[];
}

interface Delimiter {
  sign: string;
  length: number;
  opens: boolean;
  closes: boolean;
  /** Collé à des lettres ou des chiffres des deux côtés : sans sa paire, il reste écrit. */
  isInside: boolean;
  pair?: "open" | "close";
}

type Token = { text: string; code?: boolean } | Delimiter;

const isDelimiter = (token: Token): token is Delimiter => "sign" in token;

const SPACE = /^\s$/;
const PUNCTUATION = /^[\p{P}\p{S}]$/u;
const LETTER = /^[\p{L}\p{N}]$/u;

const isSpace = (c: string | undefined) => c === undefined || SPACE.test(c);
const isPunctuation = (c: string | undefined) => c !== undefined && PUNCTUATION.test(c);
const isLetter = (c: string | undefined) => c !== undefined && LETTER.test(c);

/** Le mot, au sens large, où tombe `at` : un chemin, une adresse, un nom de fichier. */
function wordAround(chars: readonly string[], at: number): string {
  let from = at;
  let to = at;
  while (from > 0 && !isSpace(chars[from - 1])) from -= 1;
  while (to < chars.length && !isSpace(chars[to])) to += 1;
  return chars.slice(from, to).join("");
}

/** Un `_` de chemin, d’adresse ou d’identifiant ; une `*` de motif de fichiers. */
function isWritten(sign: string, word: string): boolean {
  if (sign === "_") return /[/\\@]|:\/\/|\.[\p{L}\p{N}]|[\p{L}\p{N}]_[\p{L}\p{N}]/u.test(word);
  return sign === "*" && /[^*]\*{1,2}\/|\/\*|\\\*|^\*\./.test(word);
}

function run(chars: readonly string[], at: number): number {
  let end = at;
  while (chars[end] === chars[at]) end += 1;
  return end - at;
}

/** Le `closing` qui ferme le signe ouvert en `at`, ou -1. */
function closingOf(chars: readonly string[], at: number, opening: string, closing: string): number {
  let depth = 0;
  for (let index = at; index < chars.length; index += 1) {
    if (chars[index] === "\\") index += 1;
    else if (chars[index] === opening) depth += 1;
    else if (chars[index] === closing) {
      depth -= 1;
      if (depth === 0) return index;
    }
  }
  return -1;
}

/**
 * La fin de l’adresse d’un lien, ouverte en `at`. Entre chevrons, ou pour une vue avec ses données, les parenthèses de
 * l’intérieur ne comptent pas.
 */
function addressEnd(chars: readonly string[], at: number): number {
  const start = chars
    .slice(at + 1, at + 40)
    .join("")
    .trimStart();
  const last = start.startsWith("<") ? ">" : /^vue:[^\s)]*\s*\{/.test(start) ? "}" : undefined;
  if (last === undefined) return closingOf(chars, at, "(", ")");
  return chars.findIndex((c, index) => index > at && c === ")" && chars[index - 1] === last);
}

/** `C:\…`, `\\serveur\…` : une barre y sépare des dossiers, elle n’échappe rien. */
const WINDOWS_PATH = /^[^\p{L}]*(?:[A-Za-z]:\\|\\\\)/u;

function tokensOf(chars: readonly string[], tokens: Token[]) {
  const isCut = chars.at(-1) === "…";
  let plain = "";
  const push = (token: Token) => {
    if (plain) tokens.push({ text: plain });
    plain = "";
    tokens.push(token);
  };
  for (let at = 0; at < chars.length; at += 1) {
    const c = chars[at] as string;
    const next = chars[at + 1];
    if (c === "\\" && isPunctuation(next) && !WINDOWS_PATH.test(wordAround(chars, at))) {
      plain += next;
      at += 1;
    } else if (c === "`") {
      const length = run(chars, at);
      let end = at + length;
      while (end < chars.length && !(chars[end] === "`" && run(chars, end) === length))
        end += chars[end] === "`" ? run(chars, end) : 1;
      if (end < chars.length) {
        const inside = chars.slice(at + length, end).join("");
        push({ text: /^ .*\S.* $/.test(inside) ? inside.slice(1, -1) : inside, code: true });
        at = end + length - 1;
      } else at += length - 1;
    } else if (c === "[" || (c === "!" && next === "[")) {
      const open = c === "[" ? at : at + 1;
      const close = closingOf(chars, open, "[", "]");
      if (close >= 0 && chars[close + 1] === "(") {
        const end = addressEnd(chars, close + 1);
        if (plain) tokens.push({ text: plain });
        plain = "";
        tokensOf(chars.slice(open + 1, close), tokens);
        // Coupé dans l’adresse : le libellé reste, la coupe aussi.
        if (end < 0 && isCut) tokens.push({ text: "…" });
        at = end < 0 ? chars.length : end;
      } else if (close < 0 && isCut) at = open;
      else plain += c;
    } else if (c === "*" || c === "_" || c === "~") {
      const length = run(chars, at);
      const before = chars[at - 1];
      const after = chars[at + length];
      const left = !isSpace(after) && (!isPunctuation(after) || isSpace(before) || isPunctuation(before));
      const right = !isSpace(before) && (!isPunctuation(before) || isSpace(after) || isPunctuation(after));
      const isInside = isLetter(before) && isLetter(after);
      const isLiteral =
        length > 3 ||
        (c === "~" && length !== 2) ||
        (isInside && (c === "_" || length === 1 || /^\d$/.test(before ?? ""))) ||
        (isSpace(before) && isSpace(after) && (length === 1 || after !== undefined)) ||
        isWritten(c, wordAround(chars, at));
      if (isLiteral) plain += c.repeat(length);
      else push({ sign: c, length, opens: left, closes: right, isInside });
      at += length - 1;
    } else plain += c;
  }
  if (plain) tokens.push({ text: plain });
}

function pair(tokens: readonly Token[]) {
  const open: Delimiter[] = [];
  for (const token of tokens) {
    if (!isDelimiter(token)) continue;
    const at = token.closes
      ? open.map((one) => `${one.sign}${one.length}`).lastIndexOf(`${token.sign}${token.length}`)
      : -1;
    const found = open[at];
    if (found) {
      found.pair = "open";
      token.pair = "close";
      open.length = at;
    } else if (token.opens) open.push(token);
  }
}

/** Une ligne sans ses signes. */
function lineOf(line: string): Inline {
  const tokens: Token[] = [];
  tokensOf(Array.from(line), tokens);
  pair(tokens);
  const isCut = line.endsWith("…");
  let text = "";
  const marks: Mark[] = [];
  const starts: number[] = [];
  for (const token of tokens) {
    if (!isDelimiter(token)) {
      if (token.code) marks.push({ from: text.length, to: text.length + token.text.length, kind: "code" });
      text += token.text;
    } else if (token.pair === "open") starts.push(text.length);
    else if (token.pair === "close") {
      const from = starts.pop() ?? 0;
      if (token.sign === "~") continue;
      if (token.length > 1) marks.push({ from, to: text.length, kind: "strong" });
      if (token.length !== 2) marks.push({ from, to: text.length, kind: "em" });
    } else {
      // Sans sa paire : un signe double part ; un simple ne part que d’un texte coupé, il peut être un nom.
      const isLeft = token.length > 1 ? token.isInside : !(isCut && token.opens && !token.closes);
      if (isLeft) text += token.sign.repeat(token.length);
    }
  }
  return { text, marks };
}

/** Les signes de bloc en tête de ligne : citation, titre, puce, case à cocher. Un numéro reste : il a un sens. */
const BLOCK = /^\s*(?:>\s?)*\s*(?:#{1,6}(?:\s+|$)|[-*+•](?:\s+|$)(?:\[[ xX]\]\s+)?)?/;
const RULE = /^\s*([-*_])(?:\s*\1){2,}\s*$/;
const FENCE = /^\s*(```|~~~)/;

/** Une partie de `read`, de `from` à `to`, ses marques comprises. */
export function sliceInline({ text, marks }: Inline, from: number, to = text.length): Inline {
  return {
    text: text.slice(from, to),
    marks: marks.flatMap((mark) => {
      const start = Math.max(mark.from, from);
      const end = Math.min(mark.to, to);
      return start < end ? [{ from: start - from, to: end - from, kind: mark.kind }] : [];
    }),
  };
}

/** Le texte sans ses signes, ligne par ligne, et ce qui y est marqué. */
export function readInline(markdown: string): Inline {
  let text = "";
  const marks: Mark[] = [];
  let fence: string | undefined;
  for (const raw of markdown.split(/\r?\n/)) {
    const mark = FENCE.exec(raw)?.[1];
    if (fence ? mark === fence : mark) {
      fence = fence ? undefined : mark;
      continue;
    }
    if (!fence && RULE.test(raw)) continue;
    const line = fence ? { text: raw, marks: [] } : lineOf(raw.replace(BLOCK, "").trimEnd());
    if (text) text += "\n";
    for (const one of line.marks) marks.push({ ...one, from: one.from + text.length, to: one.to + text.length });
    text += line.text;
  }
  const from = text.length - text.trimStart().length;
  return sliceInline({ text, marks }, from, text.trimEnd().length);
}

/** La première ligne, coupée entre deux mots au-delà de `max` caractères ; « … » le dit. Jamais de signe ouvert. */
export function headlineInline(markdown: string, max: number): Inline {
  const read = readInline(markdown);
  const found = /\S[^\n]*/.exec(read.text);
  if (!found) return { text: "", marks: [] };
  const line = sliceInline(read, found.index, found.index + found[0].trimEnd().length);
  const points = Array.from(line.text);
  if (points.length <= max) return line;
  const cut = points.slice(0, max).join("");
  const end = cut.slice(0, Math.max(cut.lastIndexOf(" "), 1)).trimEnd().length;
  const kept = sliceInline(line, 0, end);
  return { text: `${kept.text}…`, marks: kept.marks };
}

/** Le texte sans ses signes, là où aucune mise en forme n’est possible. */
export const plain = (markdown: string): string => readInline(markdown).text;

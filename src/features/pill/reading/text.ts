/**
 * Le texte d’un mail reçu, rangé pour la lecture (AP-124) : des règles, aucun modèle, aucun résumé. Ce qui quitte le corps
 * va dans les messages cités ou sous « Signature et mentions » : rien ne se perd. Dans le doute, le texte reste en place.
 */
import { personOf, plain } from "./people";

export interface Quoted {
  author: string;
  date?: string;
  /** Les lignes d’en-tête d’origine, telles quelles. */
  header: string;
  body: string;
  rest: string;
}

const FROM_LINE = /^\*{0,2}(?:De|From|Von|Da)\s*:\*{0,2}\s*(.+)$/i;
const DATE_LINE =
  /^\*{0,2}(?:Envoyé|Sent|Date|Gesendet|Datum|Enviado|Fecha|Inviato|Data)\s*(?:le\s*)?:\*{0,2}\s*(.*)$/i;
const SUBJECT_LINE = /^\*{0,2}(?:Objet|Subject|Betreff|Oggetto|Asunto)\s*:/i;
const WROTE = /^(?:Le|On|Am|El|Il)\s(.{6,160}?)\s*(?:a écrit|wrote|schrieb|escribió|ha scritto)\s*:?\s*$/i;
const NOTICE =
  /confidentiel|confidential|vertraulich|confidencial|riservat[oe]|intended solely|désinscrire|unsubscribe|abbestellen|abmelden|darse de baja|annulla(?:re)? l.iscrizione|ne pas (?:y )?répondre|do not reply|vous recevez (?:ce|cet|cette)\b|you(?:.re| are) receiving this|pensez à l.environnement|avant d.imprimer|before printing|voir (?:cette lettre )?dans le navigateur|view (?:it )?in (?:your )?browser|modifier mes préférences|\bRCS\b|décline toute responsabilité/i;
const IMAGE_ONLY = /^\s*\[?(?:cid:[^\]\s]+|https?:\/\/\S+\.(?:gif|png|jpe?g)\S*)\]?\s*$/i;
const RULE = /^\s*(?:-{3,}|_{8,}|\*{3,})\s*$/;

/** Sans les signes posés devant la ponctuation par la lecture du HTML. */
export const bare = (text: string) => text.replace(/\\([\\*_`[\]<>|])/g, "$1");

const isBlank = (line: string | undefined) => line === undefined || line.trim() === "";

/** L’adresse d’un lien, courte : « boutique.example/… ». L’adresse entière reste sous le lien. */
export function shortUrl(url: string): string {
  try {
    const { hostname, pathname } = new URL(url);
    return `${hostname.replace(/^www\./, "")}${pathname.length > 1 ? "/…" : ""}`;
  } catch {
    return url;
  }
}

/** « Suivre mon colis<https://…> », « boutique ( https://… ) » : un lien nommé ; une adresse seule se raccourcit. */
export function tidyLinks(text: string): string {
  return text
    .replace(/([^\s:()[\]|][^:()[\]|\n]*?) \( (https?:\/\/[^\s)]+) \)/g, "[$1]($2)")
    .replace(/([^\s<>|*()[\]][^<>|\n()[\]]*?)<(https?:\/\/[^>\s]+)>/g, (_, words: string, url: string) => {
      // Le libellé est la dernière phrase avant l’adresse : « Un empêchement ? Changer la date<…> ».
      const cut = Math.max(words.lastIndexOf("? "), words.lastIndexOf(". "), words.lastIndexOf(": ")) + 1;
      return `${words.slice(0, cut)}${cut ? " " : ""}[${words.slice(cut).trim()}](${url})`;
    })
    .replace(
      /(\]\(|^|[\s(<])(https?:\/\/[^\s)<>\]]*[^\s)<>\].,;:!?])(>?)/g,
      (whole: string, before: string, url: string) =>
        before === "](" ? whole : `${before === "<" ? "" : before}[${shortUrl(url)}](${url})`,
    );
}

/** Un texte coupé à 72 colonnes redevient des paragraphes. */
const rejoin = (lines: string[]) =>
  lines
    .join("\n")
    .replace(/([^\n]{58,})\n(?=[\p{Ll}])/gu, "$1 ")
    .trim();

/** Un tableau vide, ou d’une seule case, ne servait qu’à la mise en page. */
const layoutTables = (lines: string[]) =>
  lines.flatMap((line) => {
    if (!/^\s*\|/.test(line)) return [line];
    const cells = line
      .split("|")
      .map((cell) => cell.trim())
      .filter(Boolean);
    if (cells.length === 0) return [""];
    return cells.length === 1 && !/^:?-+:?$/.test(cells[0] as string) ? ["", cells[0] as string, ""] : [line];
  });

/** Le texte propre et ce qui se replie : signature, mentions, images sans fichier. */
function splitRest(lines: string[]): { body: string[]; rest: string[] } {
  const signature = lines.findIndex((line, index) => index > 0 && (/^--\s*$/.test(line) || /^_{8,}\s*$/.test(line)));
  const rest = signature >= 0 ? lines.slice(signature + 1).filter((line) => !/^_{8,}\s*$/.test(line)) : [];
  const body: string[] = [];
  for (const line of signature >= 0 ? lines.slice(0, signature) : lines)
    (NOTICE.test(line) || IMAGE_ONLY.test(line) ? rest : body).push(line);
  // L’adresse postale qui suit une mention part avec elle.
  const address = (line: string) =>
    rest.length > 0 && /\b\d{5}\b/.test(line) && line.length < 80 && !line.includes(":");
  for (let last = body.at(-1); last !== undefined; last = body.at(-1)) {
    if (!isBlank(last) && !RULE.test(last) && !address(last)) break;
    body.pop();
    if (address(last)) rest.push(last);
  }
  // Tout serait replié : le mail n’est qu’une mention, elle reste lisible.
  if (body.every(isBlank)) return { body: lines, rest: [] };
  return { body, rest: rest.filter((line) => !isBlank(line)) };
}

/** L’en-tête d’un message cité qui commence à cette ligne : combien de lignes, qui, quand. */
function headerAt(lines: string[], index: number): { size: number; author: string; date?: string } | undefined {
  const line = bare((lines[index] ?? "").trim());
  // Une messagerie coupe « Le … a écrit : » sur deux lignes.
  for (const size of [1, 2]) {
    const wrote = WROTE.exec(size === 1 ? line : `${line} ${(lines[index + 1] ?? "").trim()}`);
    if (!wrote) continue;
    const said = wrote[1] as string;
    const cut = /^(.*?),\s*([^,<]+?)\s*(?:<[^>]*>)?$/.exec(said);
    return { size, author: cut?.[2] ?? said, ...(cut?.[1] ? { date: cut[1] } : {}) };
  }
  const from = FROM_LINE.exec(line);
  if (!from) return undefined;
  const next = lines.slice(index + 1, index + 8).map((following) => following.trim());
  if (!next.some((following) => DATE_LINE.test(following)) || !next.some((following) => SUBJECT_LINE.test(following)))
    return undefined;
  let size = 1;
  let date: string | undefined;
  while (/^\s*\*{0,2}[\p{L} ]{1,20}\s*:/u.test(lines[index + size] ?? "")) {
    date ??= DATE_LINE.exec((lines[index + size] ?? "").trim())?.[1];
    size++;
  }
  return { size, author: personOf(from[1] as string).name, ...(date ? { date } : {}) };
}

/** Le message, puis ceux qu’il cite, du plus récent au plus ancien. */
function thread(lines: string[]): { head: string[]; earlier: Quoted[] } {
  for (let index = 0; index < lines.length; index++) {
    const header = headerAt(lines, index);
    if (!header) continue;
    let after = lines.slice(index + header.size);
    const filled = after.filter((line) => !isBlank(line));
    if (filled.filter((line) => /^\s*>/.test(line)).length > filled.length / 2)
      after = after.map((line) => line.replace(/^\s*>\s?/, ""));
    const inside = thread(after);
    const { body, rest } = splitRest(inside.head);
    return {
      head: lines.slice(0, index),
      earlier: [
        {
          author: header.author,
          ...(header.date ? { date: header.date } : {}),
          header: bare(lines.slice(index, index + header.size).join("\n")).replace(/\*\*/g, ""),
          body: tidyLinks(rejoin(body)),
          rest: tidyLinks(rest.join("\n")),
        },
        ...inside.earlier,
      ],
    };
  }
  return { head: lines, earlier: [] };
}

export const linesOf = (text: string) =>
  text
    .replace(/&nbsp;/g, "\u00a0")
    .replace(/[\u200b\u2060\ufeff]/g, "")
    .split(/\r?\n/)
    .map((line) => line.replace(/[\s\u00a0]+$/, ""));

/** Sans vides ni traits en trop ; un trait collé sous une phrase en ferait un gros titre. */
export function tidyBlocks(lines: string[]): string {
  return lines
    .join("\n")
    .replace(/\n{3,}/g, "\n\n")
    .replace(/(?:\n\s*-{3,}\s*)+$/, "")
    .replace(/^(?:\s*-{3,}\s*\n)+/, "")
    .replace(/([^\n])\n(-{2,}|={2,})(?=\n|$)/g, "$1\n\n$2")
    .trim();
}

export function readMail(text: string): { body: string; rest: string; earlier: Quoted[] } {
  const { head, earlier } = thread(layoutTables(linesOf(text)));
  const { body, rest } = splitRest(head);
  return { body: tidyLinks(tidyBlocks(body)), rest: tidyLinks(rest.join("\n")), earlier };
}

const GREETING =
  /^(?:bonjour|bonsoir|salut|madame|monsieur|hello|hi|dear|hallo|guten tag|sehr geehrte|hola|buenos días|ciao|buongiorno|gentile)\b.{0,40}$/i;

/** Les premiers mots utiles, tels qu’ils sont écrits : ni titre répété (`said`), ni salutation. */
export function firstWords(text: string, said = ""): string {
  const lines = text
    .slice(0, 6000)
    .split("\n")
    .map((line) =>
      bare(line)
        .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
        .replace(/\(?\s*<?https?:\/\/[^\s)>]+>?\s*\)?/g, "")
        .replace(/^[\s>#|*-]+|[*_`|]/g, "")
        .trim(),
    )
    .filter((line) => /\p{L}/u.test(line) && !/^cid:|^\[/.test(line));
  const start = lines.findIndex((line) => line.length > 12 && !GREETING.test(line) && plain(line) !== plain(said));
  return lines.slice(Math.max(0, start)).join(" ").slice(0, 160);
}

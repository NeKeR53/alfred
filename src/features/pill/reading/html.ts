/**
 * Le HTML d’un mail, en texte mis en forme (AP-119) : une lettre se lit comme les autres mails, avec les tailles et les
 * couleurs d’Alfred. Rien ne se charge du réseau. L’original reste à portée, sous « Message d’origine ».
 */

/** Un document ou un bloc HTML, pas un texte qui cite une balise. */
export const isHtml = (text: string) =>
  /^\s*(?:<!doctype html|<html[\s>]|<\?xml|<(?:body|div|table|p|head|style|center)[\s>])/i.test(text);

const HIDDEN = "script,style,head,template,title,noscript,iframe,object,svg,form input,[hidden]";
const BLOCKS = new Set(
  "address article aside blockquote center dd div dl dt fieldset figure footer form header main nav p section".split(
    " ",
  ),
);

const isHidden = (element: Element) =>
  /display\s*:\s*none|visibility\s*:\s*hidden|mso-hide\s*:\s*all/i.test(element.getAttribute("style") ?? "");

const flat = (text: string) => text.replace(/[ \t\r\n]+/g, " ");
/** Les signes de Markdown du texte d’origine restent du texte. */
const escaped = (text: string) =>
  flat(text)
    .replace(/([\\*`[\]<>|])/g, "\\$1")
    .replace(/(^|\s)_|_(?=\s|$)/g, (found) => found.replace("_", "\\_"));

function wrapped(text: string, sign: string): string {
  const inner = text.trim();
  if (!inner || inner.includes("\n")) return text;
  return `${text.startsWith(" ") ? " " : ""}${sign}${inner}${sign}${text.endsWith(" ") ? " " : ""}`;
}

/** Des lignes de même largeur, sans bloc dedans : des données. Le reste est de la mise en page. */
function dataRows(table: Element): Element[][] | undefined {
  if (table.querySelector("table")) return undefined;
  const rows = [...table.querySelectorAll("tr")].map((row) => [...row.children]);
  const width = rows[0]?.length ?? 0;
  if (rows.length < 2 || width < 2 || rows.some((row) => row.length !== width)) return undefined;
  if (table.querySelector("h1,h2,h3,ul,ol,img,p + p")) return undefined;
  if (rows.some((row) => row.every((cell) => !cell.textContent?.trim()))) return undefined;
  return rows;
}

function children(node: Node): string {
  return [...node.childNodes].map(write).join("");
}

const inline = (node: Node) =>
  children(node)
    .replace(/\s*\n\s*/g, " ")
    .trim();

function list(element: Element): string {
  const isOrdered = element.tagName === "OL";
  const items = [...element.children].map((item, index) => {
    const text = children(item)
      .trim()
      .replace(/\n{2,}/g, "\n")
      .replace(/\n/g, "\n   ");
    return text ? `${isOrdered ? `${index + 1}.` : "-"} ${text}` : "";
  });
  return `\n\n${items.filter(Boolean).join("\n")}\n\n`;
}

function link(element: Element): string {
  const text = inline(element);
  const href = element.getAttribute("href")?.trim() ?? "";
  if (!text) return "";
  return /^(?:https?|mailto):/i.test(href) && !text.includes("](")
    ? `[${text}](${href.replace(/[\s()]/g, (char) => encodeURIComponent(char).replace("(", "%28").replace(")", "%29"))})`
    : text;
}

function write(node: Node): string {
  if (node.nodeType === Node.TEXT_NODE) return escaped(node.textContent ?? "");
  if (node.nodeType !== Node.ELEMENT_NODE) return "";
  const element = node as Element;
  if (isHidden(element)) return "";
  const tag = element.tagName.toLowerCase();
  const heading = /^h([1-6])$/.exec(tag);
  if (heading) {
    const text = inline(element);
    return text ? `\n\n${"#".repeat(Number(heading[1]))} ${text}\n\n` : "";
  }
  switch (tag) {
    case "br":
      return "\n";
    case "hr":
      return "\n\n---\n\n";
    case "b":
    case "strong":
      return wrapped(children(element), "**");
    case "i":
    case "em":
      return wrapped(children(element), "*");
    case "a":
      return link(element);
    case "ul":
    case "ol":
      return list(element);
    case "img": {
      // Une image se dit par son texte ; un point de suivi n’en a pas.
      const alt = flat(element.getAttribute("alt") ?? "").trim();
      return alt ? `*${escaped(alt)}*` : "";
    }
    case "pre":
      return `\n\n\`\`\`\n${element.textContent ?? ""}\n\`\`\`\n\n`;
    case "table": {
      const rows = dataRows(element);
      if (!rows) return `\n\n${children(element)}\n\n`;
      const lines = rows.map((row) => `| ${row.map(inline).join(" | ")} |`);
      return `\n\n${[lines[0], `|${" --- |".repeat(rows[0]?.length ?? 0)}`, ...lines.slice(1)].join("\n")}\n\n`;
    }
    case "td":
    case "th":
      return `\n\n${children(element)}\n\n`;
    default:
      return BLOCKS.has(tag) ? `\n\n${children(element)}\n\n` : children(element);
  }
}

export function htmlToText(html: string): string {
  const { body } = new DOMParser().parseFromString(html, "text/html");
  for (const hidden of body.querySelectorAll(HIDDEN)) hidden.remove();
  return children(body)
    .replace(/[ \u00a0]*\n[ \t]*(?=\n|\S)/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** Les premiers mots d’un HTML, sans le lire en entier : assez pour une ligne de liste. */
export function htmlStart(html: string): string {
  const body = html.slice(Math.max(0, html.search(/<body[\s>]/i)), 60_000);
  return body
    .replace(/<(style|script|title|head)\b[\s\S]*?<\/\1>/gi, "")
    .replace(/<\/(?:p|div|td|tr|h\d|li)>|<br\s*\/?>/gi, "\n")
    .replace(/<a\b[^>]*>[^<]*(?:navigateur|browser)[^<]*<\/a>/gi, "")
    .replace(/<[^>]*>/g, "")
    .replace(/&nbsp;|&#160;/g, " ")
    .replace(/&amp;/g, "&")
    .replace(/&(?:#39|apos|rsquo);/g, "’")
    .replace(/&quot;/g, '"');
}

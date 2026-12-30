/**
 * Un contenu préparé par un agent, rangé pour la grande vue (AP-124). Un mail se reconnaît à ses champs (« De », « À »)
 * ou à sa petite ligne (« Paul Morel, 16:52 »). Un envoi garde son texte entier, signature comprise.
 */
import type { SheetMessage, SheetPerson } from "socle-ui";
import type { PillShow } from "../core";
import { htmlStart, htmlToText, isHtml } from "./html";
import { domainOf, type Field, filesOf, peopleOf, personOf, plain, type Role, roleOf, signedLine } from "./people";
import { documentText, firstWords, linesOf, literal, type Quoted, readMail, tidyBlocks } from "./text";

export interface Head {
  title: string;
  caption?: string;
  message?: SheetMessage & { date?: string };
  fields: Field[];
  files: { name: string; size?: string }[];
}

export interface Reading extends Head {
  body: string;
  /** Signature, mentions légales : repliées. */
  rest: string;
  earlier: Quoted[];
  /** Champs trouvés en tête du texte d’un ticket : repliés. */
  details: Field[];
  /** Un jour d’agenda : une ligne par rendez-vous. */
  agenda: { time: string; what: string; where?: string }[];
  /** Le HTML reçu, tel quel. */
  original?: string;
}

/** Une image seule, sans texte : elle se montre nue. */
export const isPicture = (show: PillShow) => show.image !== undefined && !show.body;

/** Un fichier montré tel quel, ou une photo : la visionneuse en fait sa feuille. */
export const isFile = (show: PillShow) => show.file !== undefined || (isPicture(show) && !show.action);

const byRole = (show: PillShow) => {
  const found: Partial<Record<Role, string>> = {};
  for (const field of show.fields ?? []) {
    const role = roleOf(field.label);
    if (role && field.value.trim()) found[role] = field.value;
  }
  return found;
};

/** Les domaines déjà vus dans les messages reçus : une adresse d’ailleurs se montre d’office avant un envoi. */
export function knownDomains(shows: readonly PillShow[]): Set<string> {
  const people = shows
    .filter((show) => !show.action)
    .map(byRole)
    .flatMap(({ from, to, cc }) => [from, to, cc].flatMap(peopleOf));
  return new Set(people.flatMap((person) => domainOf(person) ?? []));
}

/** « Mairie » et « Mairie de Vernois » : la petite ligne raccourcit souvent le nom. */
const isSameName = (one: string, other: string) =>
  plain(one).startsWith(plain(other)) || plain(other).startsWith(plain(one));

/** L’en-tête seul : une ligne de liste ne lit pas le reste. */
export function headOf(show: PillShow, known: ReadonlySet<string>): Head {
  const role = byRole(show);
  const others = (show.fields ?? []).filter((field) => !roleOf(field.label));
  const signed = signedLine(show.caption);
  // « Jira, mis à jour à 15:40 » avec un statut et une priorité : un ticket, pas une personne.
  const isSigned = signed !== undefined && !show.action && !isPicture(show) && others.length === 0;
  const isDraft = show.action !== undefined && role.to !== undefined;
  if (!isDraft && !role.from && !isSigned)
    return {
      title: show.label,
      ...(show.caption ? { caption: show.caption } : {}),
      fields: show.fields ?? [],
      files: [],
    };
  const from = role.from ? personOf(role.from) : isDraft ? undefined : signed?.from;
  // La petite ligne répète l’en-tête : elle ne se lit pas deux fois.
  const isSaid =
    signed !== undefined &&
    from !== undefined &&
    (isSameName(signed.from.name, from.name) || (from.address !== undefined && signed.from.address === from.address));
  const shown = (person: SheetPerson): SheetPerson =>
    isDraft && person.address && !known.has(domainOf(person) ?? "") ? { ...person, isAddressShown: true } : person;
  const date = (isSaid ? signed.date : undefined) ?? role.date;
  const caption = isSaid ? undefined : show.caption;
  const kept = (show.fields ?? []).filter((field) => {
    const known = roleOf(field.label);
    return known && known !== "subject" && known !== "files";
  });
  return {
    title: role.subject ?? show.label,
    ...(caption ? { caption } : {}),
    message: {
      ...(from ? { from } : {}),
      to: peopleOf(role.to).map(shown),
      cc: peopleOf(role.cc).map(shown),
      bcc: peopleOf(role.bcc).map(shown),
      ...(date ? { date } : {}),
      isDraft,
      ...(isDraft ? {} : { details: kept }),
    },
    fields: others,
    files: filesOf(role.files),
  };
}

export const excerptOf = (show: PillShow) =>
  isPicture(show) || show.file ? "" : firstWords(isHtml(show.body) ? htmlStart(show.body) : show.body, show.label);

/** « **Statut** : En cours | **Priorité** : Haute » : les champs d’un ticket. */
const META = /^\*\*[^*]+\*\*\s*:[^|]+(?:\|\s*\*\*[^*]+\*\*\s*:[^|]+)+$/;
const APPOINTMENT =
  /^[-*]\s+\*{0,2}(\d{1,2}[:h]\d{2})\s*[-–]\s*(\d{1,2}[:h]\d{2})\*{0,2}\s*:?\s*(.+?)(?:\s*\(([^)]+)\))?$/;

/** Un titre du texte qui répète celui de la fenêtre ou le nom de qui écrit. */
function withoutTitle(body: string, head: Head): string {
  const said = [head.title, head.message?.from?.name ?? ""].map(plain).filter(Boolean);
  return body
    .split("\n")
    .filter((line, index) => index >= 12 || !said.includes(plain(line.replace(/[#*_]/g, ""))))
    .join("\n")
    .trim();
}

export function readingOf(show: PillShow, known: ReadonlySet<string>): Reading {
  const head = headOf(show, known);
  const original = isHtml(show.body) ? show.body : undefined;
  const text = original ? htmlToText(original) : show.body;
  const reading: Reading = {
    ...head,
    body: text,
    rest: "",
    earlier: [],
    details: [],
    agenda: [],
    ...(original ? { original } : {}),
  };
  // Ce qui part se lit mot pour mot.
  if (show.action && head.message) return original ? reading : { ...reading, body: literal(text, false) };
  if (head.message) {
    const mail = readMail(text, original === undefined);
    return { ...reading, ...mail, body: withoutTitle(mail.body, head) };
  }
  const lines = linesOf(original ? text : documentText(text, show.base !== undefined));
  const details: Field[] = [];
  while (lines.length > 0 && (lines[0]?.trim() === "" || META.test(lines[0] ?? ""))) {
    for (const [, label = "", value = ""] of (lines.shift() ?? "").matchAll(/\*\*([^*]+)\*\*\s*:\s*([^|]+)/g))
      if (!head.fields.some((field) => plain(field.label) === plain(label)))
        details.push({ label: label.trim(), value: value.trim() });
  }
  const filled = lines.filter((line) => line.trim());
  const agenda = filled.flatMap((line) => {
    const found = APPOINTMENT.exec(line);
    if (!found) return [];
    const [, start, end, what = "", where] = found;
    return [{ time: `${start} – ${end}`, what, ...(where ? { where } : {}) }];
  });
  if (agenda.length > 1 && agenda.length === filled.length) return { ...reading, body: "", details, agenda };
  return { ...reading, body: withoutTitle(tidyBlocks(lines), head), details };
}

export type Arrangement = "stack" | "row" | "recall" | "list" | "present";
/** Côte à côte au plus : au-delà, une liste. */
const MAX_TOGETHER = 3;

/** Comment lire ces contenus, sans que l’agent le dise. `mainId` : celui à juger, les autres se rappellent. */
export function arrangementOf(
  contents: readonly { id: string; show: PillShow }[],
  together: boolean,
): { arrangement: Arrangement; mainId?: string } {
  // Un fichier, ou une photo sans rien à décider : la visionneuse, seul ou dans une suite. Une maquette se juge.
  // Un récit aussi : ses mots se lisent sous ce qu’il montre (AP-129).
  if (contents.some(({ show }) => isFile(show) || show.say?.length)) return { arrangement: "present" };
  if (contents.length < 2) return { arrangement: "stack" };
  if (together) {
    const acting = contents.filter(({ show }) => show.action);
    if (acting.length === 1) return { arrangement: "recall", mainId: acting[0]?.id as string };
    if (contents.length <= MAX_TOGETHER) return { arrangement: "row" };
  }
  return { arrangement: contents.some(({ show }) => show.image) ? "present" : "list" };
}

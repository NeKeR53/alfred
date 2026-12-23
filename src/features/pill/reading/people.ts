/** Qui écrit, à qui : les champs d’un contenu préparé par un agent, dans les cinq langues d’Alfred (AP-119). */
import type { SheetPerson } from "socle-ui";
import type { PillShow } from "../api";

export type Role = "from" | "to" | "cc" | "bcc" | "subject" | "date" | "files";
export type Field = NonNullable<PillShow["fields"]>[number];

/** Sans accent, espace ni apostrophe : « Pièces jointes » et « pieces jointes » se valent. */
export const plain = (text: string) =>
  text
    .normalize("NFD")
    .replace(/[\u0300-\u036f\s'’]/g, "")
    .toLowerCase();

const ROLES: Record<Role, string> = {
  from: "de from von da expediteur sender absender remitente mittente",
  to: "a to an para per destinataire destinataires recipient recipients",
  cc: "cc copie encopie kopie copia copy",
  bcc: "cci bcc cco ccn copiecachee",
  subject: "objet sujet subject betreff asunto oggetto",
  date: "date envoye envoyele sent recu recule received datum gesendet fecha enviado data inviato",
  files: "piecesjointes piecejointe pj attachments attachment anhange anhang adjuntos adjunto allegati allegato",
};
const BY_LABEL = new Map(
  Object.entries(ROLES).flatMap(([role, labels]) => labels.split(" ").map((label) => [label, role as Role] as const)),
);

export const roleOf = (label: string): Role | undefined => BY_LABEL.get(plain(label));

const ADDRESS = /^[^\s@<>]+@[^\s@<>]+$/;

/** « Paul Morel <paul@…> », « paul@… » ou « Paul Morel ». */
export function personOf(text: string): SheetPerson {
  const found = /^\s*"?([^"<]*?)"?\s*<([^>]+)>\s*$/.exec(text);
  if (found) return { name: found[1] || (found[2] as string), address: found[2] as string };
  const name = text.trim();
  return ADDRESS.test(name) ? { name, address: name } : { name };
}

/**
 * Une liste de personnes. Une virgule sépare aussi « Morel, Paul <paul@…> » : on ne coupe qu’après une adresse, personne
 * n’est coupé en deux.
 */
export function peopleOf(text = ""): SheetPerson[] {
  return text
    .replace(/(>|@[^\s,;<>]+)\s*,/g, "$1;")
    .split(";")
    .map((part) => part.trim())
    .filter(Boolean)
    .map(personOf);
}

export const domainOf = (person: SheetPerson) => person.address?.split("@")[1]?.toLowerCase();

/** « facade.jpg (2,1 Mo), plan.pdf » : le nom entier et la taille. */
export function filesOf(text = ""): { name: string; size?: string }[] {
  return text
    .split(/;\s*|,\s+(?=[^()]*(?:\(|,|;|$))/)
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      const found = /^(.*?)\s*\(([^)]*\d[^)]*)\)$/.exec(part);
      return found ? { name: found[1] as string, size: found[2] as string } : { name: part };
    });
}

const NAME = /^(?:[\p{Lu}][\p{L}'’.-]*)(?:\s+[\p{L}'’.-]+){0,4}$/u;
const WHEN =
  /\d{1,2}\s*[:h]\s*\d{2}|\d{4}-\d{2}-\d{2}|\d{1,2}[/.]\d{1,2}|^\d{1,2}\.?\s+(?:de\s+)?\p{L}{3,}|^\p{L}+\s+\d{1,2}\b/u;

/** « Paul Morel, 22 déc. » : qui, puis quand. `undefined` si la ligne dit autre chose (« plan.md, page 3 »). */
export function signedLine(caption = ""): { from: SheetPerson; date: string } | undefined {
  const cut = /^(.+?),\s*(.+)$/.exec(caption.trim());
  if (!cut) return undefined;
  const [, who = "", when = ""] = cut;
  const from = personOf(who);
  return (from.address || NAME.test(who)) && WHEN.test(when) ? { from, date: when } : undefined;
}

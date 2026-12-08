/**
 * Compte rendu d’une réunion par le modèle réglé pour les pages (`oneShot`) : résumé, décisions, actions (qui, quoi,
 * échéance). Une longue transcription est découpée : chaque partie est résumée, puis les résumés sont fondus en un
 * seul compte rendu.
 */
import { oneShot } from "../agent/oneShot";
import { api, type MeetingSummary } from "./api";

/** Une partie de transcription envoyée en une fois : loin de la limite du contexte de `oneShot` (120 000 signes). */
export const PART_CHARACTERS = 90_000;

export const SUMMARY_SCHEMA = {
  type: "object",
  additionalProperties: false,
  required: ["summary", "decisions", "actions"],
  properties: {
    summary: { type: "string", description: "Résumé de la réunion en un à trois paragraphes." },
    decisions: { type: "array", items: { type: "string" }, description: "Décisions prises, une par élément." },
    actions: {
      type: "array",
      items: {
        type: "object",
        additionalProperties: false,
        required: ["owner", "task", "due"],
        properties: {
          owner: { type: "string", description: "Qui s’en charge ; chaîne vide si personne n’est nommé." },
          task: { type: "string", description: "Ce qu’il faut faire." },
          due: { type: "string", description: "Échéance telle qu’elle est dite ; chaîne vide sinon." },
        },
      },
    },
  },
} as const;

const INSTRUCTION =
  "Rédige le compte rendu de cette réunion, en français, à partir de sa transcription (chaque ligne : instant, locuteur, texte). Le résumé dit les sujets traités et les conclusions. Les décisions sont celles qui ont été prises, pas les idées évoquées. Les actions disent qui fait quoi et pour quand, seulement si c’est dit. N’invente rien : une information absente reste absente.";

const PART_INSTRUCTION =
  "Voici une partie de la transcription d’une longue réunion. Rédige le compte rendu de cette partie seulement, en français : résumé, décisions prises, actions (qui, quoi, échéance si elle est dite). N’invente rien.";

const MERGE_INSTRUCTION =
  "Voici les comptes rendus des parties successives d’une même réunion. Fonds-les en un seul compte rendu, en français : un résumé d’ensemble, les décisions sans doublon, les actions sans doublon (la dernière version d’une action l’emporte). N’invente rien.";

/** Découpe un texte en parties de `size` signes au plus, entre deux lignes. */
export function splitLines(text: string, size = PART_CHARACTERS): string[] {
  const parts: string[] = [];
  let current = "";
  for (const line of text.split("\n")) {
    if (current && current.length + line.length + 1 > size) {
      parts.push(current);
      current = "";
    }
    current = current ? `${current}\n${line}` : line;
  }
  if (current) parts.push(current);
  return parts;
}

type Ask = typeof oneShot;

/** Rédige et enregistre le compte rendu ; rend la réunion à jour. */
export async function writeSummary(id: string, ask: Ask = oneShot) {
  const { text, title } = await api.transcript(id);
  if (!text.trim()) throw new Error("La réunion n’a pas encore de transcription.");
  const parts = splitLines(text);
  const summarize = (instruction: string, context: unknown) =>
    ask(
      { instruction, context, schema: SUMMARY_SCHEMA as unknown as Record<string, unknown> },
      "Réunions",
    ) as Promise<MeetingSummary>;
  let summary: MeetingSummary;
  if (parts.length === 1) {
    summary = await summarize(INSTRUCTION, { titre: title, transcription: text });
  } else {
    const pieces: MeetingSummary[] = [];
    for (const [index, part] of parts.entries()) {
      pieces.push(
        await summarize(PART_INSTRUCTION, {
          titre: title,
          partie: `${index + 1} sur ${parts.length}`,
          transcription: part,
        }),
      );
    }
    summary = await summarize(MERGE_INSTRUCTION, { titre: title, parties: pieces });
  }
  return api.setSummary(id, summary);
}

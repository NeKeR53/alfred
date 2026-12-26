/**
 * La demande, la question et la réponse au bas de la grande vue (AP-145). Seulement pour une question qui attend un geste :
 * un contenu à lire n’a rien à répondre.
 */
import type { SheetAsk } from "socle-ui";
import { messages } from "../../../i18n";
import { answerAction, answerChoice, answerText, approveItem, type PillQuestion } from "../api";
import { run } from "../cardActions";
import { proposalOf } from "../cards";
import type { Content } from "./useSheets";

export function askOf(question: PillQuestion | null | undefined): SheetAsk | undefined {
  if (!question || question.approval) return undefined;
  const proposal = proposalOf(question);
  const answers = proposal
    ? [{ id: proposal.item, label: proposal.action.label, isPrimary: true }]
    : [
        ...question.actions.map(({ id, label, primary }) => ({ id, label, isPrimary: primary === true })),
        ...question.choices.map(({ id, label }) => ({ id, label })),
      ];
  if (answers.length === 0) return undefined;
  const { cards } = messages().pill;
  const chosen = new Set(question.actions.map(({ id }) => id));
  return {
    question: question.question,
    ...(question.request ? { request: question.request } : {}),
    ...(question.problem ? { problem: question.problem } : {}),
    answers,
    note: { label: cards.note, send: cards.sendNote, ...(question.note ? { value: question.note } : {}) },
    onAnswer: (id) =>
      run(
        proposal
          ? approveItem(question.id, proposal.item)
          : chosen.has(id)
            ? answerAction(question.id, id)
            : answerChoice(question.id, id),
      ),
    onNote: (text) => run(answerText(question.id, text, proposal?.item)),
  };
}

/** Les contenus d’une question. Sans aucun, « Voir en grand » montre son texte : la question, ses lignes, ses choix (AP-150). */
export function contentsOf(question: PillQuestion): Content[] {
  const shown = question.items.flatMap(({ id, show }) => (show ? [{ id, show }] : []));
  if (shown.length > 0) return shown;
  const line = (title: string, detail?: string) => `- ${[title, detail].filter(Boolean).join(" : ")}`;
  const lines = [
    ...question.items.map(({ title, detail }) => line(title, detail)),
    ...question.choices.map(({ label, description }) => line(label, description)),
  ];
  const body = [question.full ?? question.question, question.context, lines.join("\n")].filter(Boolean).join("\n\n");
  return [{ id: "", show: { label: question.subject ?? question.agent, body } }];
}

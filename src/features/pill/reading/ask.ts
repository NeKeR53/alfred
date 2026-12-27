/**
 * La question et ses réponses dans la fenêtre du centre (AP-156) : la question en titre, la note et les boutons en bas.
 * Seulement pour une question qui attend un geste : un contenu à lire n’a rien à répondre.
 */
import type { SheetAsk } from "socle-ui";
import { messages } from "../../../i18n";
import { answerAction, answerChoice, answerText, approveItem, type PillQuestion } from "../api";
import { run } from "../cardActions";
import { proposalOf } from "../cards";
import type { Content } from "./useSheets";

/** Début de l’identifiant d’un contenu annoncé (`contents.rs`) : il ne demande rien. */
const ANNOUNCED = "content:";

export function askOf(question: PillQuestion | null | undefined): SheetAsk | undefined {
  // Un contenu annoncé se lit : il ne demande rien.
  if (!question || question.id.startsWith(ANNOUNCED)) return undefined;
  const { approval: label, cards } = messages().pill;
  const { hints } = cards;
  const said = { question: question.question, ...(question.problem ? { problem: question.problem } : {}) };
  const { approval } = question;
  if (approval)
    return {
      ...said,
      // « Toujours ici » reste dans la conversation.
      answers: approval.options
        .filter(({ kind }) => kind !== "allowAlways")
        .map(({ id, kind }) => ({
          id,
          label: label[kind],
          hint: kind === "allow" ? hints.allow : hints.deny,
          isPrimary: kind === "allow",
        })),
      onAnswer: (id) => run(answerAction(question.id, id)),
    };
  const proposal = proposalOf(question);
  const answers = proposal
    ? [{ id: proposal.item, label: proposal.action.label, hint: hints.approve, isPrimary: true }]
    : [
        ...question.actions.map(({ id, label, primary }) => ({
          id,
          label,
          hint: hints.action,
          isPrimary: primary === true,
        })),
        ...question.choices.map(({ id, label, description }) => ({ id, label, hint: description ?? hints.choice })),
      ];
  // Des contenus sans bouton ni choix se regardent : la réponse se dit ou s’écrit près de l’icône (AP-90).
  if (answers.length === 0 && question.items.some((item) => item.show)) return undefined;
  const chosen = new Set(question.actions.map(({ id }) => id));
  return {
    ...said,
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

/**
 * Les contenus d’une question. Sans aucun, le centre montre ce que la carte plie (AP-150, AP-155) : sa suite, le détail
 * d’un accord, ses lignes. La question est le titre de la fenêtre et les choix sont ses boutons : ni l’un ni l’autre ne
 * s’écrit deux fois.
 */
export function contentsOf(question: PillQuestion): Content[] {
  const shown = question.items.flatMap(({ id, show }) => (show ? [{ id, show }] : []));
  if (shown.length > 0) return shown;
  const line = (title: string, detail?: string) => `- ${[title, detail].filter(Boolean).join(" : ")}`;
  const lines = [
    ...question.items.map(({ title, detail }) => line(title, detail)),
    ...question.choices.flatMap(({ label, description }) => (description ? [line(label, description)] : [])),
  ];
  const detail = question.approval?.detail.trim();
  const body = [
    question.full === question.question ? "" : question.full,
    detail && ["```", detail, "```"].join("\n"),
    question.context,
    lines.join("\n"),
  ]
    .filter(Boolean)
    .join("\n\n");
  return [{ id: "", show: { label: question.subject ?? question.agent, body: body || (question.request ?? "") } }];
}

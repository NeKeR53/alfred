import { ChoicePrompt } from "socle-ui";
import type { ApprovalRequest } from "../harness";
import type { AgentQuestion } from "./agentQuestions";

/** Choix que l’agent marque comme conseillé : « Suivre les builds (recommandé) ». */
const RECOMMENDED = /\((?:recommandée?|recommended|recomendad[oa]|empfohlen|consigliat[oa])\)/i;

/**
 * Question ou autorisation attendue, posée sur la saisie : `ChoicePrompt` de Socle (D-745). Un choix répond tout de
 * suite, au clic ou par son numéro quand le focus est dans la carte ; un ou deux choix courts tiennent sur une ligne.
 */
export function AgentQuestionCard({
  question,
  permission,
  disabled,
  onAnswer,
  onRespond,
}: {
  question?: AgentQuestion;
  permission?: ApprovalRequest;
  disabled?: boolean;
  onAnswer: (text: string) => void;
  onRespond: (optionId: string) => void;
}) {
  if (permission) {
    const expected = permission.options.find(({ kind }) => kind === "allow")?.id;
    return (
      <ChoicePrompt
        kind="permission"
        question={permission.title}
        detail={permission.detail}
        options={permission.options.map(({ id, label }) => ({ id, label, isPrimary: id === expected }))}
        onChoose={(answer) => "id" in answer && onRespond(answer.id)}
      />
    );
  }
  if (!question?.question) return null;
  const expected = question.options.find((option) => RECOMMENDED.test(option));
  return (
    <ChoicePrompt
      question={question.question}
      options={question.options.map((option) => ({
        id: option,
        label: option,
        description: question.reasons?.[option],
        isPrimary: option === expected,
      }))}
      isDisabled={disabled}
      onChoose={(answer) => onAnswer("id" in answer ? answer.id : answer.text)}
    />
  );
}

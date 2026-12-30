/**
 * La carte « suite » (AP-147) : à la fin d’une réunion, des actions à cocher et un compte rendu. Le cœur dit quoi montrer ;
 * ce que l’utilisateur coche et la vue affichée restent ici, jusqu’au départ de la carte.
 */
import type { CompanionCard } from "socle-ui";
import { create } from "zustand";
import { messages } from "../../i18n";
import { formatDate, formatList, formatNumber } from "../../i18n/format";
import { copyText, followupAccept, followupMail, type PillReport, type PillSuite } from "./core";
import { run } from "./run";

export interface SuiteChoices {
  /** « carte\nligne » : ce que l’utilisateur a changé. */
  checked: Readonly<Record<string, boolean>>;
  /** Cartes qui montrent leur compte rendu. */
  report: Readonly<Record<string, boolean>>;
  /** Cartes dont le mail est déjà demandé : un second clic ne le redemande pas. */
  mailed: Readonly<Record<string, boolean>>;
}

export const useSuite = create<SuiteChoices>(() => ({ checked: {}, report: {}, mailed: {} }));

const key = (card: string, row: string) => `${card}\n${row}`;

const picked = (card: string, suite: PillSuite, { checked }: SuiteChoices) =>
  suite.rows.filter((row) => checked[key(card, row.id)] ?? row.checked).map((row) => row.id);

/** « 1 h 02 », « 24 min ». */
function length(ms: number): string {
  const minutes = Math.max(1, Math.round(ms / 60_000));
  const unit = (value: number, name: "hour" | "minute", digits = 1) =>
    formatNumber(value, { style: "unit", unit: name, unitDisplay: "short", minimumIntegerDigits: digits });
  if (minutes < 60) return unit(minutes, "minute");
  return `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, "0")}`;
}

/** Le compte rendu en texte, pour « Copier ». */
function written(suite: PillSuite): string {
  const { cards } = messages().pill;
  const part = (title: string, lines: string[]) => (lines.length > 0 ? `${title}\n${lines.join("\n")}` : "");
  return [
    suite.title,
    suite.summary,
    part(
      cards.decided,
      suite.decisions.map((decision) => `- ${decision}`),
    ),
    part(
      cards.toDo,
      suite.actions.map(({ owner, task }) => `- ${owner ? `${owner} : ` : ""}${task}`),
    ),
  ]
    .filter(Boolean)
    .join("\n\n");
}

export function suiteCard(
  report: PillReport,
  suite: PillSuite,
  choices: SuiteChoices,
  isCopied: boolean,
): Omit<CompanionCard, "icon" | "by"> & { by: string } {
  const { cards } = messages().pill;
  const id = report.id;
  const isReport = choices.report[id] === true;
  const [person] = suite.people;
  const head = isReport
    ? suite.createdAt === undefined
      ? ""
      : formatDate(suite.createdAt, { day: "numeric", month: "long" })
    : length(suite.durationMs);
  const meta = [head, suite.people.length > 0 ? cards.withPeople(formatList(suite.people)) : ""]
    .filter(Boolean)
    .join(", ");
  const base = {
    id,
    by: suite.title,
    meta,
    isWide: true,
    isWhole: true,
    ...(suite.summary ? { text: suite.summary } : {}),
  };
  if (isReport) {
    const columns = [
      { title: cards.decided, lines: suite.decisions.map((text, i) => ({ id: String(i), text })) },
      {
        title: cards.toDo,
        lines: suite.actions.map(({ owner, task }, i) => ({
          id: String(i),
          ...(owner ? { by: owner } : {}),
          text: task,
        })),
      },
    ].filter((column) => column.lines.length > 0);
    return {
      ...base,
      columns,
      answers: [
        { id: "copy", label: isCopied ? cards.copied : cards.copy, hint: cards.hints.copy, isPrimary: true },
        ...(person
          ? [
              {
                id: "mail",
                label: cards.sendTo(person),
                hint: cards.hints.mail(person),
                isChoice: true,
                isDisabled: choices.mailed[id] === true,
              },
            ]
          : []),
      ],
      tools: [{ id: "back", label: cards.back, hint: cards.hints.back, icon: null, shortcut: "escape" }],
    };
  }
  const count = picked(id, suite, choices).length;
  return {
    ...base,
    checklist: {
      question: cards.shallI,
      rows: suite.rows.map((row) => ({
        id: row.id,
        title: row.text,
        ...(row.detail ? { detail: row.detail } : {}),
        isChecked: choices.checked[key(id, row.id)] ?? row.checked,
        ...(row.time ? { time: row.time } : {}),
        ...(row.lines.length > 0 ? { excerpt: row.lines.map(({ by, text }, i) => ({ id: String(i), by, text })) } : {}),
      })),
    },
    answers: [
      {
        id: "do",
        label: count > 1 ? cards.doAll(count) : cards.doOne,
        hint: cards.hints.doAll,
        isPrimary: true,
        isDisabled: count === 0,
      },
      { id: "report", label: cards.report, hint: cards.hints.report, isChoice: true },
    ],
  };
}

export function checkRow(card: string, row: string, isChecked: boolean) {
  useSuite.setState(({ checked }) => ({ checked: { ...checked, [key(card, row)]: isChecked } }));
}

export function showReport(card: string, isShown: boolean) {
  useSuite.setState(({ report }) => ({ report: { ...report, [card]: isShown } }));
}

/** Les réponses de la carte « suite ». `false` : ce n’en est pas une. */
export function answerSuite(card: string, suite: PillSuite, answer: string): boolean {
  if (answer === "do") run(followupAccept(suite.meeting, picked(card, suite, useSuite.getState())));
  else if (answer === "report") showReport(card, true);
  else if (answer === "copy") run(copyText(written(suite), card));
  else if (answer === "mail") {
    useSuite.setState(({ mailed }) => ({ mailed: { ...mailed, [card]: true } }));
    run(followupMail(suite.meeting));
  } else return false;
  return true;
}

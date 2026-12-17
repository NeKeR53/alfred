import type { Conversation } from "./model";

/**
 * Texte d’une réponse en cours d’écriture, montré par morceaux finis (paragraphe, élément de liste, ligne de code ou de
 * tableau), comme T3 Code : le bas du relevé ne se recompose plus à chaque mot. Le premier morceau s’écrit mot à mot,
 * pour que la réponse paraisse tout de suite ; un long paragraphe se montre phrase par phrase, et un harnais qui se tait
 * montre tout ce qu’il a écrit.
 */

/** Texte retenu depuis plus longtemps : ses phrases finies se montrent. */
const SENTENCE_AFTER_MS = 600;
/** Silence du harnais après lequel tout le texte se montre, comme T3 Code. */
const QUIET_MS = 800;

const FENCE = /^\s*(?:(?:[-*+]|\d{1,9}[.)])\s+)*(`{3,}|~{3,})/;
const TITLE = /^ {0,3}(?:#{1,6}(?:\s|$)|\*\*[^*]+\*\*:?\s*$)/;
const LIST_ITEM = /^\s*(?:[-*+]|\d{1,9}[.)])\s+\S/;
const TABLE_ROW = /^\s*\|/;
const SENTENCE_END = /[.!?…](?=\s)/g;

/** Fin du dernier morceau fini de `text`. Un titre attend la suite qu’il annonce ; un tableau, sa ligne de tirets. */
export function finishedLength(text: string, sentences = false): number {
  let end = 0;
  let start = 0;
  let fence = "";
  let title = false;
  let rows = 0;
  let sentenceEnd = 0;
  for (let newline = text.indexOf("\n"); ; newline = text.indexOf("\n", start)) {
    const complete = newline >= 0;
    const line = text.slice(start, complete ? newline : undefined);
    const mark = FENCE.exec(line)?.[1] ?? "";
    if (!fence && !title && start > 0 && (LIST_ITEM.test(line) || (complete && TITLE.test(line)))) end = start;
    if (!complete) break;
    start = newline + 1;
    if (fence) {
      if (mark.startsWith(fence)) fence = "";
      end = start;
    } else if (mark) {
      fence = mark;
      title = false;
    } else if (!line.trim()) {
      if (!title) end = start;
    } else {
      title = TITLE.test(line);
      rows = TABLE_ROW.test(line) ? rows + 1 : 0;
      if (rows > 1) end = start;
      continue;
    }
    rows = 0;
  }
  if (sentences && !fence && !title && !rows)
    for (const match of text.slice(end).matchAll(SENTENCE_END)) sentenceEnd = end + match.index + 1;
  return Math.max(end, sentenceEnd);
}

/**
 * Ce qui se montre de `next`, dont la dernière réponse s’écrit encore ; `next` lui-même s’il n’y a rien à retenir.
 * `shown` est la version affichée : son texte ne raccourcit jamais. `shownFor` est le temps écoulé depuis qu’il a
 * grandi, `quietFor` depuis le dernier événement du harnais.
 */
export function finishedPart(
  next: Conversation,
  shown: Conversation | undefined,
  shownFor: number,
  quietFor: number,
): Conversation {
  const turn = next.turns.at(-1);
  const item = turn?.items.at(-1);
  if (turn?.status !== "running" || item?.kind !== "message" || quietFor >= QUIET_MS) return next;
  const text = item.content;
  const finished = finishedLength(text, shownFor >= SENTENCE_AFTER_MS);
  if (!finished) return next;
  const before = messageText(shown, turn.id, item.id);
  const length = text.startsWith(before) ? Math.max(finished, before.length) : finished;
  if (length >= text.length) return next;
  const items = [...turn.items.slice(0, -1), { ...item, content: text.slice(0, length) }];
  return { ...next, turns: [...next.turns.slice(0, -1), { ...turn, items }] };
}

/** Texte affiché d’un message ; vide s’il ne l’est pas encore. */
export function messageText(conversation: Conversation | undefined, turnId: string, itemId: string): string {
  const turn = conversation?.turns.at(-1);
  const item = turn?.id === turnId ? turn.items.at(-1) : undefined;
  return item?.kind === "message" && item.id === itemId ? item.content : "";
}

/** Vrai si seule la date du message en cours d’écriture change : rien à redessiner. */
export function sameDisplay(left: Conversation | undefined, right: Conversation): boolean {
  const [a, b] = [left?.turns.at(-1), right.turns.at(-1)];
  if (!left || !a || !b || left.turns.length !== right.turns.length || a.items.length !== b.items.length) return false;
  const last = b.items.at(-1);
  return (
    last?.kind === "message" &&
    messageText(left, b.id, last.id) === last.content &&
    sameFields(left, right, ["turns", "updatedAt"]) &&
    left.turns.every((turn, index) => index === left.turns.length - 1 || turn === right.turns[index]) &&
    sameFields(a, b, ["items"]) &&
    a.items.every((item, index) => index === a.items.length - 1 || item === b.items[index])
  );
}

function sameFields<T extends object>(left: T, right: T, except: (keyof T)[]): boolean {
  const keys = new Set([...Object.keys(left), ...Object.keys(right)] as (keyof T)[]);
  return [...keys].every((key) => except.includes(key) || Object.is(left[key], right[key]));
}

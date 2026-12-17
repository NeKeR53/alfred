/**
 * Lecture à voix haute d’une réponse pendant que l’agent l’écrit : à une demande dictée, Alfred commence à parler
 * dès sa première phrase complète, au lieu d’attendre la fin de toute la réponse.
 *
 * Le texte des messages du tour (Markdown) est suivi au fil des événements ; ce qui précède la dernière fin de
 * phrase est mis en texte simple et la part nouvelle part à la synthèse, qui dit chaque phrase dès qu’elle est
 * complète. La fin du tour envoie le reste et clôt la lecture.
 */
import { addStreamedSpeech, beginStreamedSpeech, endStreamedSpeech } from "../voice/api";
import { useVoice } from "../voice/store";
import { maskViewLinks } from "./lib/viewLinks";
import { plainText, QUESTION_BLOCK_LANGUAGE, type Turn } from "./model";

interface Reading {
  turnId: string;
  /** Longueur du texte brut (Markdown) déjà confié à la synthèse, par message. */
  sent: Map<string, number>;
  /** Les envois partent dans l’ordre, après l’ouverture de la lecture. */
  chain: Promise<unknown>;
  failed: boolean;
}

const readings = new Map<string, Reading>();

/** La voix doit-elle lire la réponse de ce tour ? Une demande dictée, voix active, lecture des réponses permise. */
function wanted(turn: Turn): boolean {
  if (!turn.user.spoken) return false;
  const status = useVoice.getState().status;
  return status?.enabled !== false && status?.readReplies !== false;
}

/** Ce qui précède la dernière fin de phrase (ou de ligne), hors d’un bloc de code encore ouvert. */
export function completeSentences(markdown: string): string {
  let text = markdown;
  const fences = text.split("```").length - 1;
  if (fences % 2 === 1) text = text.slice(0, text.lastIndexOf("```"));
  let end = -1;
  for (const match of maskViewLinks(text).matchAll(/[.!?…:;](?=\s)|\n/g)) end = (match.index ?? 0) + match[0].length;
  return end < 0 ? "" : text.slice(0, end);
}

/**
 * Confie à la synthèse le texte nouveau du tour, sans le bloc de question (il devient une carte). Un message est clos
 * par la fin du tour, par un autre message, ou par une activité s’il finit sur une ponctuation : une activité peut
 * aussi arriver au milieu d’une phrase encore en cours d’écriture.
 */
function sendNew(reading: Reading, turn: Turn, ended: boolean) {
  const lastMessage = turn.items.reduce(
    (last, item, index) => (item.kind === "message" && item.content.trim() ? index : last),
    -1,
  );
  for (const [index, item] of turn.items.entries()) {
    if (item.kind !== "message" || !item.content.trim()) continue;
    const [content, question] = item.content.split(`\`\`\`${QUESTION_BLOCK_LANGUAGE}`);
    const closed =
      ended ||
      index < lastMessage ||
      question !== undefined ||
      (index < turn.items.length - 1 && /[.!?…:;]["»”’)\]*_`]*\s*$/.test(content));
    send(reading, item.id, closed ? content : completeSentences(content), closed);
    if (question !== undefined) return;
  }
}

/**
 * Le blanc final est rendu au texte, que `plainText` retire : sans lui, la synthèse garderait la dernière phrase
 * jusqu’au texte suivant (« 3. » peut devenir « 3.5 »). Un message clos finit sur un saut de ligne.
 */
function send(reading: Reading, itemId: string, raw: string, closed: boolean) {
  const sent = reading.sent.get(itemId) ?? 0;
  if (raw.length <= sent) return;
  const slice = raw.slice(sent);
  reading.sent.set(itemId, raw.length);
  const delta = plainText(slice);
  const end = closed || /\n\s*$/.test(slice) ? "\n" : " ";
  const text = delta ? ` ${delta}${end}` : end;
  if (text === " ") return;
  reading.chain = reading.chain.then(() => (reading.failed ? undefined : addStreamedSpeech(text)));
}

/** Le tour a reçu du texte : dit les nouvelles phrases complètes. */
export function readAlong(conversationId: string, turn: Turn | undefined) {
  if (turn?.status !== "running" || !wanted(turn)) return;
  let reading = readings.get(conversationId);
  if (reading?.turnId !== turn.id) {
    const opened: Reading = { turnId: turn.id, sent: new Map(), chain: Promise.resolve(), failed: false };
    opened.chain = beginStreamedSpeech().catch(() => {
      opened.failed = true;
    });
    reading = opened;
    readings.set(conversationId, reading);
  }
  sendNew(reading, turn, false);
}

/**
 * Le tour est fini : dit le reste et clôt la lecture. Rend `false` si la réponse n’était pas lue au fil de l’eau
 * (réponse arrivée d’un bloc) : l’appelant la lit alors entière, comme avant.
 */
export function finishReading(conversationId: string, turn: Turn, status: Turn["status"]): boolean {
  const reading = readings.get(conversationId);
  if (!reading || reading.turnId !== turn.id) return false;
  readings.delete(conversationId);
  if (status === "done") sendNew(reading, turn, true);
  reading.chain = reading.chain.then(() => (reading.failed ? undefined : endStreamedSpeech())).catch(() => undefined);
  return true;
}

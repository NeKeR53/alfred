/**
 * Un fil par agent (AP-15, docs/agents-et-pastille.md). L’utilisateur ne voit plus de conversations : chaque agent a
 * un seul fil, ouvert par son entrée du menu. Derrière le fil, l’agent change de session du harnais sans que rien ne
 * se coupe à l’écran :
 *
 * - **Fil** : la conversation marquée `thread` de l’agent. Au premier passage, la conversation la plus récente de
 *   l’agent (ni de page, ni d’automatisation, ni tâche déléguée) devient son fil ; sans elle, un fil neuf. Rien n’est
 *   supprimé ni archivé : les autres conversations de l’agent forment son historique, dans sa page.
 * - **Session neuve** au message suivant quand le dernier échange est trop ancien (péremption, 6 h par défaut), quand
 *   la session devient trop longue (40 tours, ou 150 Ko de messages), ou quand l’agent l’a demandé (`fresh_start`).
 *   Elle reçoit un relevé borné (résumés du carnet, mémoire, derniers messages), jamais l’ancienne conversation.
 *
 * Ce fichier ne contient que des règles pures ; le magasin (`store.ts`) les applique.
 */
import { ALFRED_AGENT, agentOfConversation, type RosterAgent } from "../roster/store";
import type { Conversation, ConversationHeader, Turn } from "./model";
import { replayedHistory, utf8Length } from "./model";

/** Péremption par défaut d’une session : au-delà, le message suivant part dans une session neuve. */
export const DEFAULT_SESSION_HOURS = 6;
/** Bornes du réglage « Nouvelle session après » (heures). */
export const MIN_SESSION_HOURS = 1;
export const MAX_SESSION_HOURS = 72;
/** Session trop longue : nombre de tours depuis son ouverture. */
export const MAX_SESSION_TURNS = 40;
/** Session trop longue : poids des messages échangés depuis son ouverture (octets UTF-8). */
export const MAX_SESSION_BYTES = 150_000;
/** Derniers messages repris par une session neuve, et leur poids maximal. */
export const RECENT_TURNS = 4;
export const RECENT_BYTES = 6_000;
/** Relevé d’une session fermée, écrit dans le carnet de l’agent. */
export const DIGEST_TURNS = 12;
export const MAX_DIGEST = 4_000;

/** Pourquoi une session neuve s’ouvre. */
export type SessionReason = "stale" | "long" | "fresh";

/** Session du harnais en cours dans le fil : où elle a commencé, et pourquoi. */
export interface ThreadSession {
  /** Premier tour de la session. */
  turn: string;
  startedAt: number;
  reason: SessionReason;
  /** Sujet donné par l’agent (`fresh_start`). */
  topic?: string;
}

/** Agent d’une conversation, sans repli : `undefined` vaut Alfred. */
const ownerOf = (header: Pick<ConversationHeader, "agent">) => header.agent ?? ALFRED_AGENT;

/** Conversation qui peut devenir le fil de son agent : ni de page, ni d’automatisation, ni tâche déléguée. */
export function isThreadCandidate(header: ConversationHeader): boolean {
  return !header.archived && header.started && !header.origin && !header.parent;
}

/**
 * Fil de l’agent : sa conversation marquée `thread`, non archivée. `adopt` : la conversation qui le deviendra au
 * premier passage (la plus récemment active parmi les candidates), quand aucune n’est marquée.
 */
export function threadOf(
  headers: readonly ConversationHeader[],
  agent: string,
): { thread?: ConversationHeader; adopt?: ConversationHeader } {
  const own = headers.filter((header) => ownerOf(header) === agent);
  const thread = own.find((header) => header.thread && !header.archived);
  if (thread) return { thread };
  const adopt = own
    .filter(isThreadCandidate)
    .sort((left, right) => right.updatedAt - left.updatedAt || right.createdAt - left.createdAt)[0];
  return adopt ? { adopt } : {};
}

/**
 * Historique de l’agent dans sa page : ses autres conversations (anciennes conversations, tâches confiées, passages
 * d’automatisation), la plus récente d’abord. Une conversation d’un agent retiré revient à Alfred, comme ailleurs.
 */
export function historyOf(
  headers: readonly ConversationHeader[],
  agent: string,
  working: readonly Pick<RosterAgent, "id">[],
  threadId: string | undefined,
): ConversationHeader[] {
  return headers
    .filter(
      (header) =>
        header.id !== threadId && header.started && !header.archived && agentOfConversation(header, working) === agent,
    )
    .sort((left, right) => right.createdAt - left.createdAt);
}

/** Agent dont `id` est le fil, sinon `undefined` (ancienne conversation, page, tâche). */
export function threadAgent(header: Pick<ConversationHeader, "thread" | "agent"> | undefined): string | undefined {
  return header?.thread ? ownerOf(header) : undefined;
}

/** Tours de la session en cours (depuis son premier tour), sans le tour courant. */
export function sessionTurns(conversation: Conversation, currentTurnId?: string): Turn[] {
  const start = conversation.session
    ? conversation.turns.findIndex((turn) => turn.id === conversation.session?.turn)
    : 0;
  return conversation.turns.slice(Math.max(start, 0)).filter((turn) => turn.id !== currentTurnId);
}

/** Fin du dernier échange : la fin de son tour, sinon son début. */
function lastExchangeAt(turns: readonly Turn[]): number | undefined {
  const last = turns.at(-1);
  return last ? (last.endedAt ?? last.startedAt) : undefined;
}

/**
 * La session neuve à ouvrir avant ce message, ou `null` pour reprendre celle du fil. Seul un fil change de session ;
 * une conversation de page, une tâche déléguée ou une ancienne conversation gardent la leur.
 */
export function sessionRotation(
  conversation: Conversation,
  now: number,
  sessionHours = DEFAULT_SESSION_HOURS,
): { reason: SessionReason; topic?: string } | null {
  if (!conversation.thread || conversation.turns.length === 0) return null;
  if (conversation.freshStart) return { reason: "fresh", topic: conversation.freshStart.reason };
  const turns = sessionTurns(conversation);
  const last = lastExchangeAt(conversation.turns);
  if (last !== undefined && now - last > sessionHours * 3_600_000) return { reason: "stale" };
  if (turns.length >= MAX_SESSION_TURNS) return { reason: "long" };
  if (utf8Length(replayedHistory(turns).text) > MAX_SESSION_BYTES) return { reason: "long" };
  return null;
}

/** Texte d’un message de l’agent dans un tour : ses messages, sans activité. */
const replyOf = (turn: Turn) =>
  turn.items.flatMap((item) => (item.kind === "message" && item.content.trim() ? [item.content.trim()] : [])).join(" ");

const clip = (text: string, max: number) => {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length <= max ? flat : `${flat.slice(0, max - 1).trimEnd()}…`;
};

/**
 * Relevé d’une session fermée, pour le carnet de l’agent : ses dernières demandes et réponses, coupées, 4 Ko au plus.
 * Il est fait sans appel au modèle : le message suivant n’attend pas un résumé.
 */
export function sessionDigest(turns: readonly Turn[]): string {
  const lines = turns
    .filter((turn) => !turn.retryOf)
    .slice(-DIGEST_TURNS)
    .map((turn) => {
      const reply = replyOf(turn);
      return `- ${clip(turn.user.text, 160)}${reply ? ` → ${clip(reply, 240)}` : ""}`;
    });
  let digest = lines.join("\n");
  while (digest.length > MAX_DIGEST && lines.length > 1) {
    lines.shift();
    digest = lines.join("\n");
  }
  return digest.slice(0, MAX_DIGEST);
}

/** Derniers messages repris par une session neuve : 4 tours au plus, 6 Ko au plus. */
export function recentHistory(turns: readonly Turn[], currentTurnId?: string): string {
  const before = turns.filter((turn) => turn.id !== currentTurnId).slice(-RECENT_TURNS);
  return replayedHistory(before, undefined, RECENT_BYTES).text;
}

/** Ce que le cœur rend pour une session neuve (`roster.session.brief`). */
export interface SessionBrief {
  summaries?: string | null;
  memory?: string | null;
  errors?: string[];
}

/**
 * Consigne stable du fil, pour toute session : l’agent sait qu’il a un seul fil, et quand demander une session neuve.
 */
export const THREAD_INSTRUCTIONS =
  'Tu as un seul fil avec l’utilisateur : il ne voit jamais de « nouvelle conversation ». Alfred ouvre une session neuve derrière le fil quand le dernier échange est ancien ou que la session devient longue ; tu reçois alors tes derniers résumés, ta mémoire et les derniers messages, jamais toute l’ancienne conversation. Quand une demande ouvre un sujet sans lien avec ce qui précède, appelle `alfred fresh_start --reason "<sujet en quelques mots>" --summary "<ce qui précède et servira plus tard>"`, puis réponds : la demande suivante partira dans une session neuve. Ne l’appelle pas pour une simple suite.';

const FRESH_INTRO: Record<SessionReason, string> = {
  stale: "Session neuve de ton fil avec l’utilisateur : le dernier échange est ancien.",
  long: "Session neuve de ton fil avec l’utilisateur : la session précédente était devenue trop longue.",
  fresh: "Session neuve de ton fil avec l’utilisateur : tu as jugé que la demande ouvre un sujet nouveau.",
};

/**
 * Consigne de reprise d’une session neuve : l’agent sait qu’il repart, depuis quand, et reçoit ses résumés et sa
 * mémoire. Les derniers messages suivent à part (`recentHistory`).
 */
export function freshSessionText(
  rotation: { reason: SessionReason; topic?: string } | undefined,
  last: number | undefined,
  brief: SessionBrief | undefined,
): string {
  const when = last === undefined ? "" : ` Dernier échange : ${new Date(last).toISOString()}.`;
  return [
    `${FRESH_INTRO[rotation?.reason ?? "stale"]}${rotation?.topic ? ` Sujet : ${rotation.topic}.` : ""}${when} Ce qui précède n’est pas rejoué : ta mémoire (\`alfred memory_search\`) et ton carnet (\`alfred notebook_read\`, \`sessions.md\`) gardent le contexte.`,
    brief?.summaries ? `Tes derniers résumés de session :\n${brief.summaries}` : "",
    brief?.memory ? `Mémoire commune liée à la demande :\n${brief.memory}` : "",
  ]
    .filter(Boolean)
    .join("\n\n");
}

/** Heure du dernier échange de la conversation, avant le tour courant. */
export function lastExchange(conversation: Conversation, currentTurnId?: string): number | undefined {
  return lastExchangeAt(conversation.turns.filter((turn) => turn.id !== currentTurnId));
}

/** Péremption réglée, bornée ; une valeur absente ou fausse vaut 6 h. */
export function sessionHoursOf(value: unknown): number {
  const hours = typeof value === "number" ? value : Number.NaN;
  return Number.isFinite(hours)
    ? Math.min(MAX_SESSION_HOURS, Math.max(MIN_SESSION_HOURS, Math.round(hours)))
    : DEFAULT_SESSION_HOURS;
}

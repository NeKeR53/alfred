/**
 * Travaux de fond d’un agent (AP-48, docs/agents-et-pastille.md) : un passage d’automatisation et une tâche confiée à
 * un sous-agent ont chacun leur conversation du harnais, mais l’utilisateur ne voit qu’un fil par agent. Ils se
 * montrent donc dans ce fil, à leur heure : en direct tant qu’ils tournent, en compte rendu ensuite. Rien n’est masqué,
 * même archivé.
 *
 * Ce fichier ne contient que des règles pures sur les en-têtes, déjà chargés : aucune lecture de plus.
 */
import { ALFRED_LOCALES, alfredMessages } from "../../i18n";
import { ALFRED_AGENT } from "../roster/ids";
import type { Conversation, ConversationHeader } from "./model";
import { lastAssistantText, splitReport } from "./model";
import { threadOf } from "./thread";

/** Travaux montrés dans un fil, les plus récents. */
export const MAX_SHOWN_WORK = 200;
/** Comptes rendus dépliés d’office : les derniers. */
export const OPEN_REPORTS = 3;

type WorkHeader = Pick<ConversationHeader, "origin" | "parent" | "thread" | "started">;

/** Passage d’une automatisation, dans sa propre conversation. */
export const isAutomationRun = (header: Pick<ConversationHeader, "origin">) =>
  header.origin?.reference.startsWith("automation:") === true;

/** Nom de l’automatisation d’un passage : son origine le garde, dans la langue du jour où il a tourné. */
export function automationName(header: Pick<ConversationHeader, "origin">): string | undefined {
  if (!header.origin || !isAutomationRun(header)) return undefined;
  const { title } = header.origin;
  for (const { id } of ALFRED_LOCALES) {
    const [before = "", after = ""] = alfredMessages(id).automations.conversationOrigin("\n").split("\n");
    if (title.length > before.length + after.length && title.startsWith(before) && title.endsWith(after))
      return title.slice(before.length, title.length - after.length);
  }
  return undefined;
}

/** Conversation de fond : ni le fil d’un agent, ni une conversation de page. */
export const isBackgroundWork = (header: WorkHeader) =>
  header.started && !header.thread && (Boolean(header.parent) || isAutomationRun(header));

/** Agent dont le fil montre ce travail : le sien, sinon celui de qui l’a confié, sinon Alfred. */
export function workAgent(
  headers: readonly Pick<ConversationHeader, "id" | "agent">[],
  header: Pick<ConversationHeader, "agent" | "parent">,
): string {
  if (header.agent) return header.agent;
  if (!header.parent) return ALFRED_AGENT;
  return headers.find(({ id }) => id === header.parent)?.agent ?? ALFRED_AGENT;
}

/** Travail que `coordinator` mène lui-même, par un délégué sans autre fiche ; une mission confiée est à son agent (AP-115). */
export const isOwnWork = (
  header: Pick<ConversationHeader, "agent">,
  coordinator: Pick<ConversationHeader, "agent"> | undefined,
) => !header.agent || header.agent === (coordinator?.agent ?? ALFRED_AGENT);

/** Travaux de fond de `agent`, du plus ancien au plus récent. */
export function backgroundWorkOf(headers: readonly ConversationHeader[], agent: string): ConversationHeader[] {
  return headers
    .filter((header) => isBackgroundWork(header) && workAgent(headers, header) === agent)
    .sort((left, right) => left.createdAt - right.createdAt)
    .slice(-MAX_SHOWN_WORK);
}

/** Le fil qui montre cette conversation de fond ; `undefined` si elle n’en est pas une, ou si son agent n’a pas de fil. */
export function threadShowing(headers: readonly ConversationHeader[], id: string): string | undefined {
  const header = headers.find((known) => known.id === id);
  if (!header || !isBackgroundWork(header)) return undefined;
  return threadOf(headers, workAgent(headers, header)).thread?.id;
}

const CONTRACT = /\n?```json[ \t]*\n([\s\S]*?)\n?```[ \t]*$/;

interface Contract {
  status?: string;
  summary?: string;
}

/** Contrat de retour qui finit la réponse d’un délégué (`RETURN_CONTRACT`), et le texte sans lui. */
export function splitContract(content: string): { text: string; contract?: Contract } {
  const { text } = splitReport(content);
  const match = CONTRACT.exec(text.trimEnd());
  if (!match) return { text };
  try {
    const value = JSON.parse(match[1] ?? "") as Contract | null;
    if (value && typeof value.status === "string" && typeof value.summary === "string")
      return { text: text.slice(0, match.index).trimEnd() || value.summary, contract: value };
  } catch (error) {
    // Un bloc qui n’est pas du JSON fait partie de la réponse, comme un JSON qui n’est pas un contrat.
    if (!(error instanceof SyntaxError)) throw error;
  }
  return { text };
}

export type WorkStatusKind = "success" | "partial" | "failed" | "stopped";

/** Issue d’un travail fini : son contrat si la conversation est chargée, sinon l’issue de son dernier tour. */
export function workOutcome(header: ConversationHeader, conversation?: Conversation): WorkStatusKind {
  if (header.lastStatus === "error") return "failed";
  if (header.lastStatus !== "done") return "stopped";
  const last = conversation?.turns.at(-1);
  const status = last && header.parent ? splitContract(lastAssistantText(last)).contract?.status : undefined;
  if (status === "failed") return "failed";
  if (status === "cancelled") return "stopped";
  if (status === "partial" || status === "needs_information" || header.pendingQuestion) return "partial";
  return "success";
}

/** Passages finis depuis `since`, pour que l’agent sache au message suivant ce qu’il a fait sans l’utilisateur. */
export function backgroundNews(headers: readonly ConversationHeader[], agent: string, since: number): string {
  return backgroundWorkOf(headers, agent)
    .filter((header) => isAutomationRun(header) && header.updatedAt > since && header.lastStatus !== "running")
    .slice(-5)
    .map(
      (header) =>
        `- ${automationName(header) ?? header.title} : ${header.lastStatus === "done" ? "fait" : "non abouti"}. ${header.preview ?? ""}`,
    )
    .join("\n");
}

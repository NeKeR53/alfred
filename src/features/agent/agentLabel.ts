/**
 * Comment se nomme une conversation d’agent, partout où elle se montre ou se dit (AP-121,
 * docs/agents-et-pastille.md) : le nom de l’agent, puis ce qu’il fait en quelques mots (« Courrier · Relève tes
 * mails »). L’action vient de ce qu’Alfred sait déjà : le titre de la tâche ou de la mission, le nom de
 * l’automatisation, l’activité que l’agent déclare. Sans elle : le nom seul. Jamais un titre de conversation, ni le
 * texte d’un message : l’utilisateur parle à un agent, il ne voit plus de conversations.
 *
 * Une archive d’un fil (AP-122) porte son mois. Un worker sans fiche n’a que son action. Une conversation ordinaire (page, ancienne conversation sans agent) garde
 * son titre.
 */
import { messages } from "../../i18n";
import { localDateTime } from "../../i18n/format";
import { ALFRED_AGENT } from "../roster/ids";
import { knownAgents, rosterStore } from "../roster/store";
import { automationName, isAutomationRun, workAgent } from "./backgroundWork";
import type { Conversation, ConversationHeader } from "./model";
import { requestTurn } from "./model";

type Named = Pick<
  ConversationHeader,
  "id" | "title" | "origin" | "parent" | "thread" | "agent" | "taskKey" | "archive"
> &
  Partial<Pick<Conversation, "turns">>;
type Known = Pick<ConversationHeader, "id" | "agent">;
/** Ce qu’il faut d’une fiche pour nommer son agent. */
export type AgentCard = { id: string; name: string };

/** Conversation tenue par un agent : son fil, un travail de fond, un ancien échange avec lui. */
export const isAgentConversation = (header: Pick<Named, "origin" | "parent" | "thread" | "agent">) =>
  Boolean(header.thread || header.parent || header.agent) || isAutomationRun(header);

/** Le nom de l’agent, Alfred sans agent ; sa fiche pas encore lue : son identifiant. */
export const agentName = (id: string = ALFRED_AGENT, agents: readonly AgentCard[]) =>
  agents.find((agent) => agent.id === id)?.name ?? (id === ALFRED_AGENT ? "Alfred" : id);

/** Titre d’une tâche confiée ; rien quand le cœur l’a numérotée faute de titre (« Courrier · a3f1 », `send_to_agent`). */
export function taskAction(key: string | undefined, agent: string | undefined): string | undefined {
  const title = key?.trim();
  if (!title) return undefined;
  return agent && title.startsWith(`${agent} · `) && /^[0-9a-f]{4}$/.test(title.slice(agent.length + 3))
    ? undefined
    : title;
}

/** Ce que chaque agent a déclaré faire (`activity_start`), dit par le cœur avec ses tâches en cours. */
const declared = new Map<string, { action: string; at: number }>();

export function noteDeclared(conversation: string, action: string, at: number) {
  declared.set(conversation, { action, at });
}

/** Ce que fait cette conversation, en quelques mots ; `undefined` si Alfred ne le sait pas. */
export function actionOf(header: Named, agent: string): string | undefined {
  if (header.parent) return taskAction(header.taskKey, agent);
  if (isAutomationRun(header)) return automationName(header);
  const turn = requestTurn(header.turns ?? []);
  if (turn?.user.action) return turn.user.action;
  // Une activité déclarée vaut pour la demande en cours, pas pour la suivante.
  const known = declared.get(header.id);
  return turn && known && known.at >= turn.startedAt ? known.action : undefined;
}

/** « Courrier · Relève tes mails », « Courrier », l’action seule d’un worker, ou le titre d’une conversation ordinaire. */
export function labelOf(header: Named, headers: readonly Known[], agents: readonly AgentCard[]): string {
  if (!isAgentConversation(header)) return header.title;
  const name = agentName(workAgent(headers, header), agents);
  const action = actionOf(header, name);
  // Un worker n’est pas l’agent qui l’a lancé.
  if (header.parent && !header.agent) return action ?? messages().agent.tree.delegate;
  return !action || action === name ? name : `${name} · ${action}`;
}

/** Comme [`labelOf`], avec les agents déjà lus : hors de l’affichage (notification, voix, session du harnais). */
export const currentLabel = (header: Named, headers: readonly Known[]) =>
  labelOf(header, headers, knownAgents(rosterStore.useStore.getState().data));

/** Titre d’un travail de fond dans le fil de son agent, où le nom de l’agent est déjà dit. */
function workTitle(header: Named, agents: readonly AgentCard[]): string {
  const name = agentName(header.agent, agents);
  if (header.parent) return actionOf(header, name) ?? (header.agent ? name : messages().agent.tree.delegate);
  const automation = automationName(header);
  return automation ? messages().automations.conversationTitle(automation) : header.title;
}

const monthName = localDateTime({ month: "long", year: "numeric" });

/** « novembre 2026 », « novembre 2026 (2) » pour la deuxième partie d’un mois chargé (AP-122). */
function archiveLabel({ month, part }: NonNullable<Named["archive"]>): string {
  const [year = 0, number = 1] = month.split("-").map(Number);
  const name = monthName.format(new Date(year, number - 1, 1));
  return part > 1 ? `${name} (${part})` : name;
}

/** Une conversation dans une liste ou un en-tête : l’agent d’un fil, la tâche d’un travail de fond, sinon son titre. */
export function conversationLabel(header: Named, agents: readonly AgentCard[]): string {
  if (header.archive) return archiveLabel(header.archive);
  if (header.thread) return agentName(header.agent, agents);
  if (header.parent || isAutomationRun(header)) return workTitle(header, agents);
  return header.title || messages().agent.newConversation;
}

/** [`conversationLabel`] dans un composant ; `undefined` sans conversation. */
export function useConversationLabel(conversation: Named | undefined): string | undefined {
  const agents = knownAgents(rosterStore.useStore((state) => state.data));
  return conversation && conversationLabel(conversation, agents);
}

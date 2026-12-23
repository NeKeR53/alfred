/**
 * Agents dans le menu de gauche (AP-15, docs/agents-et-pastille.md). Après les pages, la section « Agents » : Alfred
 * toujours en haut, puis Builder pour un créateur, puis les fiches validées. Chacun a une entrée comme une page, au
 * même niveau : pas de sous-pages. Plus aucune conversation dans le menu : un clic sur un agent ouvre son fil
 * (`threadActions.ts`).
 *
 * À droite de chaque entrée : le nombre de questions qui attendent l’utilisateur (`ask_user`, `pillWaitingStore`) et
 * d’échecs pas encore vus des automatisations dont il est responsable (A-32, `alerts` de `roster.list`), sinon le
 * point « En cours » tant qu’une conversation de l’agent (son fil, une tâche) travaille ; Alfred ne l’a pas quand seul un
 * autre agent travaille, même à sa demande (AP-115). Ouvrir l’agent vaut avoir vu
 * ses échecs : son panneau les montre.
 *
 * Chemin de chargement : Alfred et Builder sont connus sans le cœur, les fiches arrivent avec `roster.list`, les
 * questions avec `pill.state`. Une panne garde les entrées connues.
 */
import { workAgent } from "../features/agent/backgroundWork";
import { toggleAgentProfile, useAgentProfileOpen } from "../features/agent/conversationViews";
import type { ConversationHeader } from "../features/agent/model";
import { useAgents } from "../features/agent/store";
import { CONVERSATION_STATE_LABEL, type ConversationState, conversationState } from "../features/agent/summary";
import { openThread } from "../features/agent/threadActions";
import { markFailuresSeen } from "../features/automations/supervision";
import { pillWaitingStore, threadTarget, type WaitingQuestion } from "../features/pill/waiting";
import { openAgentCard } from "../features/roster/editRequest";
import {
  ALFRED_AGENT,
  agentOfConversation,
  knownAgents,
  type RosterAgent,
  rosterStore,
  workingAgents,
} from "../features/roster/store";
import { messages } from "../i18n";
import { errorMessage } from "../lib/errors";
import { useRetain } from "./domainStore";
import { notify } from "./notifications";
import { isCreator, useShell } from "./store";
import type { AgentEntry, AgentZone } from "./types";

/** États d’une conversation qui font dire « En cours » à l’entrée de son agent. */
const BUSY: readonly ConversationState[] = ["working", "waiting"];

/**
 * Entrées des agents, Alfred d’abord, puis chaque agent qui travaille ici dans l’ordre de la liste. `waiting` : la
 * conversation de chaque question qui attend l’utilisateur ; une question d’une conversation archivée ou inconnue
 * compte pour son agent quand même, comme la pastille la montre.
 */
export function agentEntries(
  headers: readonly ConversationHeader[],
  stateOf: (header: ConversationHeader) => ConversationState,
  agents: readonly (Pick<RosterAgent, "id" | "name" | "icon" | "iconUrl" | "hue"> & { alerts?: number })[],
  waiting: readonly Pick<WaitingQuestion, "conversation">[] = [],
): AgentEntry[] {
  const alfred = agents.find((agent) => agent.id === ALFRED_AGENT) ?? { id: ALFRED_AGENT, name: "Alfred" };
  const all = [alfred, ...agents.filter((agent) => agent.id !== ALFRED_AGENT)];
  // Le worker d’un agent est à cet agent, pas à Alfred ; un agent absent de la liste non plus (AP-115).
  const leaders = new Map(headers.map((header) => [header.id, workAgent(headers, header)]));
  const agentOf = (conversation: string) =>
    agentOfConversation({ agent: leaders.get(conversation) ?? threadTarget(conversation) }, agents);
  return all.map((agent) => ({
    id: agent.id,
    name: agent.name,
    ...(agent.icon ? { icon: agent.icon } : {}),
    ...("iconUrl" in agent && agent.iconUrl ? { iconUrl: agent.iconUrl } : {}),
    ...("hue" in agent && agent.hue ? { hue: agent.hue } : {}),
    questions: waiting.filter(({ conversation }) => agentOf(conversation) === agent.id).length,
    ...(agent.alerts ? { alerts: agent.alerts } : {}),
    working: headers.some(
      (header) => !header.archived && leaders.get(header.id) === agent.id && BUSY.includes(stateOf(header)),
    ),
  }));
}

/** Libellé lu d’une entrée : son nom, puis ses questions ou « En cours ». */
export function agentEntryLabel(entry: AgentEntry): string {
  const t = messages().shell;
  const said = [
    ...(entry.questions > 0 ? [t.agentQuestions(entry.questions)] : []),
    ...(entry.alerts ? [t.agentAlerts(entry.alerts)] : []),
  ];
  if (said.length > 0) return `${entry.name}, ${said.join(", ")}`;
  return entry.working ? `${entry.name}, ${CONVERSATION_STATE_LABEL.working}` : entry.name;
}

/** Entrées des agents du menu, et l’agent dont le fil (ou un ancien échange) est ouvert. */
export function useAgentZone(): AgentZone {
  const headers = useAgents((state) => state.headers);
  const runtime = useAgents((state) => state.runtime);
  const activeId = useAgents((state) => state.activeId);
  const creator = useShell((state) => isCreator(state));
  // Lu une fois l’espace connu : la liste appartient à l’espace, une lecture d’avant serait aussitôt refaite.
  const spaceKnown = useShell((state) => Boolean(state.snapshot?.path));
  useRetain(spaceKnown ? rosterStore : undefined);
  const roster = rosterStore.useStore((state) => state.data);
  // Questions qui attendent l’utilisateur : lues avec l’espace, comme la liste des agents.
  useRetain(spaceKnown ? pillWaitingStore : undefined);
  const waiting = pillWaitingStore.useStore((state) => state.data);
  // Avant `working` : un hook placé après empêcherait le compilateur de garder la liste, et la bande se redessinerait à
  // chaque morceau de réponse.
  const profileOpen = useAgentProfileOpen();
  const working = workingAgents(knownAgents(roster), creator);
  const active = activeId ? headers.find((header) => header.id === activeId) : undefined;
  return {
    agents: agentEntries(headers, (header) => conversationState(header, runtime[header.id]), working, waiting),
    activeAgent: active ? agentOfConversation(active, working) : undefined,
    profileOpen,
    // Sans conversation, il n’y a pas de panneau : sa fiche s’ouvre dans les Réglages.
    onToggleProfile: (agent) => {
      if (!toggleAgentProfile()) openAgentCard(agent);
    },
    onOpen: (agent) => {
      if (working.find((known) => known.id === agent)?.alerts) markFailuresSeen(agent);
      void openThread(agent).catch((error: unknown) =>
        notify({ title: messages().shell.agentZone.notOpened, description: errorMessage(error), tone: "error" }),
      );
    },
  };
}

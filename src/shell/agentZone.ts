/**
 * Zone de la page Agent dans le menu de gauche, comme la section Agents de OneApp : les conversations non archivées
 * et hors conversations de page (`pageOrigin.ts`), une ligne chacune, avec son icône d’état en tête (D-628 de
 * socle-ui). Ordre choisi par l’utilisateur (`agentOrder`) : la plus récemment créée d’abord (défaut : une réponse ou
 * un échec ne déplace aucune ligne), ou la plus récemment active. Au survol : Renommer et Archiver ; la fenêtre d’une
 * conversation ajoute « Ouvrir dans une fenêtre ».
 *
 * Les délégués d’une coordinatrice sont rangés sous elle (`conversationTree`) : elle montre leur état et s’ouvre
 * dépliée quand l’un d’eux attend une réponse ou a échoué.
 *
 * Agents (AP-6) : chaque agent a sa section, sous son nom, avec ses conversations ; celles d’Alfred (toutes celles
 * d’avant les agents) gardent la section « Conversations d’Alfred ». Une conversation d’un agent qui ne travaille plus
 * ici (fiche retirée, Builder hors profil créateur) revient sous Alfred. Une mission confiée à un agent est dans la
 * section de cet agent et dit de qui elle vient (« Délégué de … »).
 */
import {
  type ConversationNode,
  conversationTree,
  delegatesAlert,
  delegatesSummary,
  familyState,
  rowState,
} from "../features/agent/conversationTree";
import { PROVIDER_LABEL } from "../features/agent/harness/types";
import type { ConversationHeader } from "../features/agent/model";
import { listedConversations } from "../features/agent/pageOrigin";
import { useAgents } from "../features/agent/store";
import { CONVERSATION_STATE_LABEL, type ConversationState, conversationState } from "../features/agent/summary";
import {
  ALFRED_AGENT,
  agentOfConversation,
  knownAgents,
  type RosterAgent,
  rosterStore,
  workingAgents,
} from "../features/roster/store";
import { messages, useT } from "../i18n";
import { errorMessage } from "../lib/errors";
import { useRetain } from "./domainStore";
import type { MenuEntryStatus } from "./menuZones";
import { notify } from "./notifications";
import { type AgentOrder, isCreator, useShell } from "./store";
import type { AgentZone, AgentZoneGroup, ConversationRow } from "./types";

/** État d’une conversation rendu par la pastille d’une entrée du menu ; une conversation en veille n’en a pas. */
const STATUS: Record<ConversationState, MenuEntryStatus | undefined> = {
  attention: "waiting",
  error: "error",
  working: "running",
  waiting: "running",
  done: "ok",
  idle: undefined,
};

/** Dernière activité d’une conversation et de ses délégués. */
const lastActivity = (node: ConversationNode): number =>
  Math.max(node.header.updatedAt ?? 0, ...node.delegates.map((delegate) => delegate.header.updatedAt ?? 0));

/** Tri des conversations selon l’ordre choisi : la plus récemment créée, ou la plus récemment active, d’abord. */
const byOrder =
  (order: AgentOrder) =>
  (left: ConversationNode, right: ConversationNode): number =>
    order === "activity"
      ? lastActivity(right) - lastActivity(left) || right.header.createdAt - left.header.createdAt
      : right.header.createdAt - left.header.createdAt;

function conversationRow(node: ConversationNode, windowAction: boolean): ConversationRow {
  const { header } = node;
  const text = messages().shell.agentZone;
  const shown = familyState(node);
  const children = node.delegates.map((delegate) => conversationRow(delegate, windowAction));
  return {
    id: header.id,
    label: node.label,
    status: STATUS[shown],
    state: rowState(node),
    ...(node.delegateOf ? { meta: node.delegateOf } : {}),
    // Un délégué resté en haut dit de qui il est le délégué, à la place du harnais.
    details: `${node.delegateOf ?? PROVIDER_LABEL[header.provider] ?? header.provider} · ${CONVERSATION_STATE_LABEL[shown]}`,
    actions: [
      { id: "rename", label: text.rename, icon: "pencil" },
      ...(windowAction ? [{ id: "window", label: text.openInWindow, icon: "app-window" }] : []),
      { id: "archive", label: text.archive, icon: "archive" },
    ],
    ...(children.length ? { children, summary: delegatesSummary(node), expanded: delegatesAlert(node) } : {}),
  };
}

export function agentZoneRows(
  headers: readonly ConversationHeader[],
  stateOf: (header: ConversationHeader) => ConversationState,
  windowAction = true,
  order: AgentOrder = "created",
): ConversationRow[] {
  return conversationTree(listedConversations(headers), stateOf, headers)
    .sort(byOrder(order))
    .map((node) => conversationRow(node, windowAction));
}

/**
 * Conversations rangées par agent : Alfred d’abord, puis chaque agent qui travaille ici, dans l’ordre de la liste. Un
 * agent sans conversation n’a pas de lignes (sa section ne s’affiche pas).
 */
export function agentZoneSections(
  headers: readonly ConversationHeader[],
  stateOf: (header: ConversationHeader) => ConversationState,
  agents: readonly Pick<RosterAgent, "id" | "name">[],
  windowAction = true,
  order: AgentOrder = "created",
): Array<{ agent: Pick<RosterAgent, "id" | "name">; rows: ConversationRow[] }> {
  const listed = listedConversations(headers);
  const alfred = agents.find((agent) => agent.id === ALFRED_AGENT) ?? { id: ALFRED_AGENT, name: "Alfred" };
  const all = [alfred, ...agents.filter((agent) => agent.id !== ALFRED_AGENT)];
  return all.map((agent) => ({
    agent,
    rows: conversationTree(
      listed.filter((header) => agentOfConversation(header, agents) === agent.id),
      stateOf,
      headers,
    )
      .sort(byOrder(order))
      .map((node) => conversationRow(node, windowAction)),
  }));
}

const failed = (title: string) => (error: unknown) =>
  notify({ title, description: errorMessage(error), tone: "error" });

/** Zone de l’entrée Agent ; `openWindow` ouvre une conversation seule dans sa fenêtre (absent : pas d’action). */
export function useAgentZone(openWindow?: (conversation: string) => void): AgentZone {
  const text = useT().shell.agentZone;
  const headers = useAgents((state) => state.headers);
  const runtime = useAgents((state) => state.runtime);
  const activeId = useAgents((state) => state.activeId);
  const order = useShell((state) => state.agentOrder);
  const creator = useShell((state) => isCreator(state));
  // Lu une fois l’espace connu : la liste appartient à l’espace, une lecture d’avant serait aussitôt refaite.
  const spaceKnown = useShell((state) => Boolean(state.snapshot?.path));
  useRetain(spaceKnown ? rosterStore : undefined);
  const roster = rosterStore.useStore((state) => state.data);
  const working = workingAgents(knownAgents(roster), creator);
  const sections = agentZoneSections(
    headers,
    (header) => conversationState(header, runtime[header.id]),
    working,
    Boolean(openWindow),
    order,
  );
  /** Nouvelle conversation avec `agent` : un brouillon vide du même agent est repris plutôt que doublé. */
  const startWith = (agent: string) => {
    const agents = useAgents.getState();
    const open = agents.activeId ? agents.loaded[agents.activeId] : undefined;
    const reusable = open && !open.started && (open.agent ?? ALFRED_AGENT) === agent;
    const id = reusable ? open.id : agents.create({ agent }).id;
    void agents.open(id).catch(failed(text.notOpened));
    useShell.getState().setView({ kind: "agent" });
  };
  const others: AgentZoneGroup[] = sections.slice(1).map(({ agent, rows }) => ({
    id: agent.id,
    title: agent.name,
    rows,
    newLabel: messages().roster.newConversationWith(agent.name),
    onNew: () => startWith(agent.id),
  }));
  return {
    rows: sections[0]?.rows ?? [],
    others,
    activeId: activeId ?? undefined,
    visible: 8,
    onOpen: (id) => void useAgents.getState().open(id).catch(failed(text.notOpened)),
    onAction: (id, action, value) => {
      const agents = useAgents.getState();
      if (action === "rename" && value) void agents.rename(id, value).catch(failed(text.notRenamed));
      else if (action === "archive") void agents.archive(id).catch(failed(text.notArchived));
      else if (action === "window") openWindow?.(id);
    },
    onNew: () => {
      const agents = useAgents.getState();
      const open = agents.activeId ? agents.loaded[agents.activeId] : undefined;
      const id = open && !open.started ? open.id : agents.create().id;
      void agents.open(id).catch(failed(text.notOpened));
      useShell.getState().setView({ kind: "agent" });
    },
  };
}

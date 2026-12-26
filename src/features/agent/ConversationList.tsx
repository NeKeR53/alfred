import { Archive, FileText } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { type Action, type DetailSection, Drawer, type TreeNode, TreeView } from "socle-ui";
import { useShallow } from "zustand/react/shallow";
import { useT } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { knownAgents, rosterStore } from "../roster/store";
import { conversationLabel } from "./agentLabel";
import { isOwnWork } from "./backgroundWork";
import { type ConversationNode, conversationTree, delegatesActive, familyState } from "./conversationTree";
import type { AgentTask } from "./harness";
import type { Conversation, ConversationHeader } from "./model";
import { openWork } from "./openedWork";
import { TaskModal } from "./panel/TaskModal";
import { delegateTasks, type TaskRows, taskRows, tasksSection, useTaskClock } from "./panel/TasksSection";
import { useAgents } from "./store";
import { CONVERSATION_STATE_LABEL, type ConversationState, conversationState } from "./summary";

/**
 * Ordre du suivi, comme la liste des agents de OneApp (`useAgents`) : la plus récemment créée d’abord. Une
 * conversation garde sa place pendant qu’elle travaille ou attend une réponse.
 */
export function compareConversations(left: ConversationHeader, right: ConversationHeader) {
  return right.createdAt - left.createdAt;
}

/** État de la ligne, comme `panelAgentState` de OneApp : une conversation en attente compte comme au travail. */
function rowState(state: ConversationState): ConversationState {
  return state === "waiting" ? "working" : state;
}

/**
 * Jour courant (`toDateString`), relu après chaque affichage de la liste, comme l’heure l’était pendant l’affichage :
 * React Compiler peut figer une valeur lue pendant l’affichage, sans dépendance.
 */
export function useToday(): string {
  const [today, setToday] = useState(() => new Date().toDateString());
  useEffect(() => {
    const now = new Date().toDateString();
    if (now !== today) setToday(now);
  });
  return today;
}

/** Dernière activité, comme dans OneApp : l’heure aujourd’hui (`today`, en `toDateString`), le jour et le mois avant. */
function lastActivity(at: number, today: string) {
  const date = new Date(at);
  return date.toDateString() === today
    ? date.toLocaleTimeString(intlLocale(), { hour: "2-digit", minute: "2-digit" })
    : date.toLocaleDateString(intlLocale(), { day: "numeric", month: "short" });
}

/**
 * Méta d’une ligne du suivi : l’état qui compte (au travail, réponse attendue, en échec, à consulter) ; pour une
 * conversation en veille, l’heure de sa dernière activité.
 */
function conversationMeta(node: ConversationNode, today: string) {
  const state = rowState(familyState(node));
  return state === "idle" ? lastActivity(node.header.updatedAt, today) : CONVERSATION_STATE_LABEL[state];
}

/** Groupe d’une conversation dans la liste : le document d’une page, ou un agent d’Alfred (fenêtre détachée). */
export interface ConversationGroup {
  id: string;
  label: string;
  /** Icône du nœud ; par défaut, celle d’un document. */
  icon?: ReactNode;
}

const GROUP_PREFIX = "groupe:";

/**
 * Conversations rangées par groupe (`groupOf`) : un nœud par groupe, déplié tant que l’utilisateur ne l’a pas replié.
 * Sans `groupOf`, ou sans aucune conversation groupée, l’arbre reste tel quel.
 */
function useGroups(
  t: ReturnType<typeof useT>,
  tree: readonly ConversationNode[],
  groupOf: ((header: ConversationHeader) => ConversationGroup | undefined) | undefined,
  expansion: { expandedIds: string[]; onExpandedChange: (ids: string[]) => void },
) {
  const [folded, setFolded] = useState<ReadonlySet<string>>(new Set());
  const groups = new Map<string, { group: ConversationGroup; members: ConversationNode[] }>();
  const order: Array<{ group: string } | { node: ConversationNode }> = [];
  for (const node of tree) {
    const group = groupOf?.(node.header);
    if (!group) {
      order.push({ node });
      continue;
    }
    const key = `${GROUP_PREFIX}${group.id}`;
    const known = groups.get(key);
    if (known) known.members.push(node);
    else {
      groups.set(key, { group, members: [node] });
      order.push({ group: key });
    }
  }
  const groupIds = [...groups.keys()];
  return {
    nodes: (toNode: (node: ConversationNode) => TreeNode): TreeNode[] =>
      order.map((entry) => {
        if ("node" in entry) return toNode(entry.node);
        const { group, members } = groups.get(entry.group) as { group: ConversationGroup; members: ConversationNode[] };
        return {
          id: entry.group,
          label: group.label,
          icon: group.icon ?? <FileText size={16} />,
          meta: t.agent.conversationCount(members.length),
          children: members.map(toNode),
        };
      }),
    /** Conversation à ouvrir pour un nœud : la sienne, ou la plus récente du groupe. */
    conversationOf: (id: string) => (groups.has(id) ? groups.get(id)?.members[0]?.header.id : id),
    expandedIds: [...groupIds.filter((id) => !folded.has(id)), ...expansion.expandedIds],
    onExpandedChange: (ids: string[]) => {
      const next = new Set(folded);
      for (const id of groupIds) {
        if (ids.includes(id)) next.delete(id);
        else next.add(id);
      }
      setFolded(next);
      expansion.onExpandedChange(ids.filter((id) => !groups.has(id)));
    },
  };
}

/**
 * Dépliage des coordinatrices du suivi, comme dans le menu de gauche : dépliée tant qu’un délégué travaille ou attend
 * une réponse, ou que le délégué ouvert est le sien ; un clic sur le chevron l’emporte, et reste retenu.
 */
function useDelegatesExpansion(nodes: readonly ConversationNode[], activeId: string | null) {
  const [chosen, setChosen] = useState<Record<string, boolean>>({});
  const parents = nodes.filter((node) => node.delegates.length);
  const isOpen = (node: ConversationNode) =>
    chosen[node.header.id] ??
    (delegatesActive(node) || node.delegates.some((delegate) => delegate.header.id === activeId));
  return {
    expandedIds: parents.filter(isOpen).map((node) => node.header.id),
    onExpandedChange: (ids: string[]) => {
      const next = { ...chosen };
      for (const node of parents)
        if (ids.includes(node.header.id) !== isOpen(node)) next[node.header.id] = ids.includes(node.header.id);
      setChosen(next);
    },
  };
}

/**
 * Tâches de la conversation ouverte : celles du harnais, puis les délégués qu’elle a lancés (`alfred delegate`), et la
 * modale d’une tâche ouverte. Partagé par le suivi des conversations et celui d’un agent (`panel/AgentActivity.tsx`).
 *
 * Seuls ses tâches et l’état de ses délégués le redessinent, pas chaque fragment reçu pendant une réponse.
 */
export function useConversationTasks(
  active: string | undefined,
  conversations: readonly ConversationHeader[],
  openConversation: (id: string) => unknown,
): { rows: TaskRows; modal: ReactNode } {
  const t = useT();
  const stopTask = useAgents((state) => state.stopTask);
  const own = useAgents((state) => (active ? state.runtime[active]?.tasks : undefined));
  const agents = knownAgents(rosterStore.useStore((state) => state.data));
  // Une mission menée par un autre agent se suit chez lui (AP-115).
  const coordinator = conversations.find((header) => header.id === active);
  const delegates = active
    ? conversations.filter((header) => header.parent === active && isOwnWork(header, coordinator))
    : [];
  const states = useAgents(
    useShallow((state) => delegates.map((header) => rowState(conversationState(header, state.runtime[header.id])))),
  );
  const activeTasks = [
    ...Object.values(own ?? {}),
    ...(active
      ? delegateTasks(
          delegates,
          active,
          (id) => states[delegates.findIndex((header) => header.id === id)] ?? ("idle" as const),
          agents,
        )
      : []),
  ];
  const taskClock = useTaskClock(activeTasks);
  // Tâche ouverte dans sa modale : elle se ferme si une autre conversation prend la place.
  const [opened, setOpened] = useState<{ conversation: string; taskId: string }>();
  const openedTask =
    opened && opened.conversation === active ? activeTasks.find((task) => task.taskId === opened.taskId) : undefined;
  const stop = async (taskId: string) => {
    if (!active) return;
    await stopTask(active, taskId).catch((error: unknown) => {
      notify({ title: t.agent.list.taskNotStopped, description: errorMessage(error), tone: "error" });
    });
  };
  const modal =
    active && openedTask ? (
      <OpenedTask
        conversationId={active}
        task={openedTask}
        onStop={() => stop(openedTask.taskId)}
        onOpenConversation={(id) => void openConversation(id)}
        onClose={() => setOpened(undefined)}
      />
    ) : null;
  const rows = taskRows(activeTasks, taskClock, {
    onStop: stop,
    // Un sous-agent s’ouvre au centre (AP-142) ; une commande ou un délégué, dans la modale.
    onOpen: (taskId) => {
      if (!active) return;
      if (own?.[taskId]?.kind === "agent") openWork(active, taskId);
      else setOpened({ conversation: active, taskId });
    },
  });
  return { rows, modal };
}

/** Modale d’une tâche : elle seule suit la conversation. */
function OpenedTask({
  conversationId,
  task,
  ...actions
}: {
  conversationId: string;
  task: AgentTask;
  onStop: () => Promise<void>;
  onOpenConversation: (id: string) => void;
  onClose: () => void;
}) {
  const conversation = useAgents((state) => state.loaded[conversationId]);
  return conversation ? <TaskModal conversation={conversation} task={task} {...actions} /> : null;
}

/**
 * Suivi des conversations dans le panneau de droite, repris de `AgentList` de OneApp : toutes les conversations, la
 * plus récemment créée d’abord, chacune avec son état (ou, en veille, l’heure de sa dernière activité) et « Archiver »
 * au survol ; les délégués sous leur coordinatrice, comme dans le menu de gauche (`TreeView`, D-260 de socle-ui).
 */
export function ConversationList({
  conversations,
  known = conversations,
  activeId,
  active,
  onArchive,
  onOpen,
  rowActions,
  title,
  onShowMore,
  orderKey = "agent-suivi",
  groupOf,
}: {
  conversations: readonly ConversationHeader[];
  /** Toutes les conversations, archivées comprises : un délégué dont la coordinatrice est archivée la nomme. */
  known?: readonly ConversationHeader[];
  activeId: string | null;
  active?: Conversation;
  /** Chaque conversation s’archive depuis sa ligne, même au travail, comme les agents de OneApp. */
  onArchive?: (header: ConversationHeader) => void;
  /** Ouvre une conversation de la liste ; absent, la page Agent l’affiche. */
  onOpen?: (id: string) => void;
  /** Actions de plus sur chaque ligne, avant « Archiver ». */
  rowActions?: (header: ConversationHeader) => Action[];
  /** Titre du panneau avec la liste. */
  title?: string;
  /** Conversations plus anciennes à montrer ; absent, tout est là. */
  onShowMore?: () => void;
  /** Clé de l’ordre des sections choisi par l’utilisateur. */
  orderKey?: string;
  /**
   * Range les conversations sous un nœud par groupe (le document d’une page) : le groupe le plus récent d’abord, une
   * conversation sans groupe à sa place. Un clic sur le groupe ouvre sa conversation la plus récente.
   */
  groupOf?: (header: ConversationHeader) => ConversationGroup | undefined;
}) {
  const t = useT();
  const open = useAgents((state) => state.open);
  const runtime = useAgents((state) => state.runtime);
  const agents = knownAgents(rosterStore.useStore((state) => state.data));
  const today = useToday();
  const states = new Map(
    conversations.map((header) => [header.id, rowState(conversationState(header, runtime[header.id]))]),
  );
  const { rows, modal: taskModal } = useConversationTasks(active?.id, conversations, onOpen ?? open);
  // Le plan de la réponse est sur la saisie, pas ici : il ne se montre qu’une fois.
  const tasks = tasksSection(rows);
  const sorted = [...conversations].sort(compareConversations);
  const attention = sorted.filter(({ id }) => ["attention", "error"].includes(states.get(id) ?? ""));
  const working = sorted.filter(({ id }) => states.get(id) === "working");
  const tree = conversationTree(sorted, (header) => states.get(header.id) ?? "idle", known, agents);
  const expansion = useDelegatesExpansion(tree, activeId);
  const grouped = useGroups(t, tree, groupOf, expansion);
  const byId = new Map(sorted.map((header) => [header.id, header]));
  const treeNode = (node: ConversationNode): TreeNode => ({
    id: node.header.id,
    // Un délégué resté en haut dit de qui il est le délégué ; sous sa coordinatrice, sa place le dit.
    label: node.delegateOf ? t.agent.tree.withRole(node.label, node.delegateOf) : node.label,
    meta: conversationMeta(node, today),
    ...(node.delegates.length ? { children: node.delegates.map(treeNode) } : {}),
  });
  const listSection: DetailSection[] = [
    {
      // Un seul arbre : la méta donne l’état, le point à gauche du titre ce qui demande l’utilisateur, sinon ce qui
      // travaille (D-698).
      id: "agent-conversations",
      title: t.agent.conversations,
      ...(attention.length
        ? {
            indicator: {
              tone: "warning" as const,
              label: t.agent.list.toHandle(attention.length),
              count: attention.length,
            },
          }
        : working.length
          ? {
              indicator: {
                tone: "running" as const,
                label: t.agent.tree.working(working.length),
                count: working.length,
              },
            }
          : {}),
      content: (
        <TreeView
          aria-label={t.agent.conversations}
          nodes={grouped.nodes(treeNode)}
          selectionMode="single"
          selectedIds={activeId ? [activeId] : []}
          onSelectionChange={(ids) => {
            const [picked] = ids;
            const id = picked && grouped.conversationOf(picked);
            if (id && id !== activeId) void (onOpen ?? open)(id);
          }}
          expandedIds={grouped.expandedIds}
          onExpandedChange={grouped.onExpandedChange}
          actions={(node) => {
            const header = byId.get(node.id);
            return onArchive && header
              ? [
                  ...(rowActions?.(header) ?? []),
                  {
                    id: "archive",
                    label: t.agent.archiveNamed(conversationLabel(header, agents)),
                    icon: <Archive size={14} />,
                    onPress: () => onArchive(header),
                  },
                ]
              : [];
          }}
        />
      ),
    },
  ];
  // Sans conversation, la liste n’afficherait qu’une phrase « Aucune… » : le suivi n’a pas de section.
  return (
    <>
      <Drawer
        header={{
          title: title ?? t.agent.page.tracking,
          actions: onShowMore ? [{ id: "more", label: t.agent.showMoreConversations, onPress: onShowMore }] : [],
        }}
        sections={conversations.length ? [...listSection, ...(tasks ? [tasks] : [])] : []}
        reorderable
        orderKey={orderKey}
        sectionIndicators
        emptyMessage={t.agent.list.none}
      />
      {taskModal}
    </>
  );
}

import { Archive, FileText } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import {
  type Action,
  type DetailSection,
  DiffStat,
  Drawer,
  PropertyRow,
  Stack,
  Text,
  type TreeNode,
  TreeView,
} from "socle-ui";
import { messages, useT } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { Commit, FileLines } from "../../lib/types";
import { notify } from "../../shell/notifications";
import {
  type ConversationNode,
  conversationLabel,
  conversationTree,
  delegatesActive,
  familyState,
} from "./conversationTree";
import type { Conversation, ConversationHeader } from "./model";
import { planSection } from "./panel/PlanSteps";
import { TaskModal } from "./panel/TaskModal";
import { delegateTasks, tasksSection, useTaskClock } from "./panel/TasksSection";
import { useShowsPlanInPanel } from "./planPanel";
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

/** État Git d’un dépôt, lu par `agentWorkspace.gitSummary` (repris de `agent_local_git_summary` de OneApp). */
export interface GitSummary {
  root: string;
  files: Array<{ path: string; state: string }>;
  additions: number | null;
  deletions: number | null;
  truncated: boolean;
}

type GitGroup = { name: string; path: string; summary?: GitSummary; error?: boolean };
export type GitChanges = { loading: boolean; groups: GitGroup[] };

const emptyGit: GitChanges = { loading: false, groups: [] };
const loadingGit: GitChanges = { loading: true, groups: [] };

/** Lectures de Git en cours, par dossier : la page et le panneau de suivi qui montrent le même état en font une. */
const readingGit = new Map<string, Promise<GitSummary>>();

function readGit(path: string): Promise<GitSummary> {
  const running = readingGit.get(path);
  if (running) return running;
  const started = invoke<GitSummary>("agentWorkspace.gitSummary", { path }).finally(() => readingGit.delete(path));
  readingGit.set(path, started);
  return started;
}

/**
 * État Git du dossier de travail de la conversation, repris de `useAgentGitChanges` de OneApp : relu au changement de
 * conversation et à chaque fin de tour.
 */
export function useWorkspaceGit(conversation?: Conversation): GitChanges {
  const [state, setState] = useState<GitChanges & { scope?: string }>(emptyGit);
  const id = conversation?.id;
  const cwd = conversation?.cwd ?? "";
  const completedTurnId = [...(conversation?.turns ?? [])].reverse().find((turn) => turn.endedAt !== undefined)?.id;
  const scope = `${id}:${cwd}`;
  // biome-ignore lint/correctness/useExhaustiveDependencies: relire Git à la fin d’un tour ou au changement de conversation.
  useEffect(() => {
    if (!id || !cwd) return;
    let cancelled = false;
    setState((previous) => (previous.scope === scope ? previous : { scope, ...loadingGit }));
    const target = { name: conversation?.title ?? "", path: cwd };
    readGit(cwd).then(
      (summary) => !cancelled && setState({ scope, loading: false, groups: [{ ...target, summary }] }),
      () => !cancelled && setState({ scope, loading: false, groups: [{ ...target, error: true }] }),
    );
    return () => {
      cancelled = true;
    };
  }, [scope, completedTurnId]);
  if (!id || !cwd) return emptyGit;
  return state.scope === scope ? state : loadingGit;
}

/** Totaux de la pastille sous la saisie, sur l’ensemble des dépôts lus. */
function gitTotals(git: GitChanges) {
  const changed = git.groups.filter((group) => group.summary?.files.length);
  const lineTotals =
    changed.length > 0 && changed.every((group) => group.summary?.additions != null && group.summary.deletions != null);
  return {
    count: git.groups.reduce((sum, group) => sum + (group.summary?.files.length ?? 0), 0),
    additions: lineTotals ? changed.reduce((sum, group) => sum + (group.summary?.additions ?? 0), 0) : undefined,
    deletions: lineTotals ? changed.reduce((sum, group) => sum + (group.summary?.deletions ?? 0), 0) : undefined,
    incomplete: git.groups.some((group) => group.error || group.summary?.truncated),
  };
}

/** Résumé compact des changements Git sous la saisie, repris de `AgentGitSummaryPill` de OneApp. */
export function GitSummaryPill({ git }: { git: GitChanges }) {
  const t = useT();
  const { count, additions, deletions, incomplete } = gitTotals(git);
  if (!count) return null;
  return (
    <Stack as="span" direction="row" gap={4} align="baseline" role="status">
      {t.agent.git.changedFiles(count)}
      {additions !== undefined && deletions !== undefined ? <DiffStat added={additions} removed={deletions} /> : null}
      {incomplete ? (
        <Text as="span" tone="muted">
          {t.agent.git.partialShort}
        </Text>
      ) : null}
    </Stack>
  );
}

/** Valeur d’une ligne de modifications : lignes ajoutées et retirées, sinon le nombre de fichiers. */
export function changesValue(files: number, lines?: { added: number; removed: number }) {
  return lines ? <DiffStat {...lines} /> : messages().agent.git.files(files);
}

type TurnLines = Record<string, FileLines>;

/**
 * Lignes des tours d’avant les photos, quand Alfred commitait chaque tour : relues dans l’historique de l’espace à
 * partir du commit de chaque tour.
 */
function useMissingLines(conversation?: Conversation) {
  const missing = (conversation?.turns ?? []).flatMap((turn) =>
    turn.commit && !turn.changedLines ? [turn.commit] : [],
  );
  const key = missing.join(",");
  const [found, setFound] = useState<Record<string, TurnLines>>({});
  useEffect(() => {
    if (!key) return;
    let cancelled = false;
    invoke<Commit[]>("space.commits", { ids: key.split(",") })
      .then((commits) => {
        if (cancelled) return;
        const entries = commits.map((commit): [string, TurnLines] => [
          commit.id,
          Object.fromEntries(
            commit.files.flatMap((file, index) => {
              const lines = commit.lines?.[index];
              return lines ? [[file, lines]] : [];
            }),
          ),
        ]);
        setFound((current) => ({ ...current, ...Object.fromEntries(entries) }));
      })
      .catch(() => {
        // Sans historique lisible, ces tours gardent le seul nombre de fichiers.
      });
    return () => {
      cancelled = true;
    };
  }, [key]);
  return found;
}

/**
 * Fichiers de l’espace modifiés par la conversation ouverte, tour après tour : chaque tour les relève entre ses deux
 * photos de l’espace (ou, pour un tour plus ancien, dans son commit).
 */
export function useSpaceChanges(conversation: Conversation): ReactNode | undefined {
  const recovered = useMissingLines(conversation);
  const files = [...new Set(conversation.turns.flatMap((turn) => turn.changedFiles ?? []))];
  if (!files.length) return undefined;
  // Lignes cumulées sur tous les tours ; sans aucun compte (binaires, historique illisible), le nombre de fichiers.
  const counted = conversation.turns.flatMap((turn) =>
    Object.values(turn.changedLines ?? (turn.commit ? recovered[turn.commit] : undefined) ?? {}),
  );
  const totals = counted.reduce(
    (sum, counts) => ({ added: sum.added + counts.added, removed: sum.removed + counts.removed }),
    { added: 0, removed: 0 },
  );
  return changesValue(files.length, counted.length ? totals : undefined);
}

function SpaceChanges({ conversation }: { conversation: Conversation }) {
  const t = useT();
  const changes = useSpaceChanges(conversation);
  return changes ? <PropertyRow label={t.agent.git.byAgent} value={changes} /> : null;
}

/**
 * Carte « Modifications » : l’état Git du dossier de travail (ce qui n’est pas encore commité), comme dans OneApp,
 * puis ce que les tours de la conversation ont changé dans l’espace (sans commit).
 */
export function ChangedFiles({ conversation, git }: { conversation: Conversation; git: GitChanges }) {
  const t = useT();
  const changed = git.groups.filter((group) => group.summary?.files.length);
  const unavailable = git.groups.filter((group) => group.error).length;
  const pending = git.loading
    ? t.agent.git.reading
    : changed.length
      ? undefined
      : unavailable
        ? t.agent.git.unavailable(unavailable)
        : t.agent.git.none;
  return (
    <>
      <PropertyRow label={t.agent.git.workFolder} value={conversation.cwd} />
      {pending !== undefined ? <PropertyRow label={t.agent.git.uncommitted} value={pending} /> : null}
      {changed.map(({ path, summary }) => (
        <PropertyRow
          key={path}
          label={t.agent.git.uncommitted}
          value={changesValue(
            summary?.files.length ?? 0,
            summary?.additions != null && summary.deletions != null
              ? { added: summary.additions, removed: summary.deletions }
              : undefined,
          )}
        />
      ))}
      <SpaceChanges conversation={conversation} />
    </>
  );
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
 * Tâches de la conversation ouverte : celles du harnais, puis les délégués qu’elle a lancés (`alfred delegate`), en
 * section du panneau, et la modale d’une tâche ouverte. Partagé par le suivi et le panneau d’un agent (AP-17).
 */
export function useConversationTasks(
  active: Conversation | undefined,
  conversations: readonly ConversationHeader[],
  openConversation: (id: string) => unknown,
): { section: DetailSection | undefined; modal: ReactNode } {
  const t = useT();
  const runtime = useAgents((state) => state.runtime);
  const stopTask = useAgents((state) => state.stopTask);
  const stateOf = (id: string) => {
    const header = conversations.find((candidate) => candidate.id === id);
    return header ? rowState(conversationState(header, runtime[id])) : "idle";
  };
  const activeTasks = [
    ...Object.values((active && runtime[active.id]?.tasks) ?? {}),
    ...(active ? delegateTasks(conversations, active.id, stateOf) : []),
  ];
  const taskClock = useTaskClock(activeTasks);
  // Tâche ouverte dans sa modale : elle se ferme si une autre conversation prend la place.
  const [opened, setOpened] = useState<{ conversation: string; taskId: string }>();
  const openedTask =
    opened && opened.conversation === active?.id
      ? activeTasks.find((task) => task.taskId === opened.taskId)
      : undefined;
  const stop = async (taskId: string) => {
    if (!active) return;
    await stopTask(active.id, taskId).catch((error: unknown) => {
      notify({ title: t.agent.list.taskNotStopped, description: errorMessage(error), tone: "error" });
    });
  };
  const modal =
    active && openedTask ? (
      <TaskModal
        conversation={active}
        task={openedTask}
        activities={runtime[active.id]?.taskActivities?.[openedTask.taskId]}
        onStop={() => stop(openedTask.taskId)}
        onOpenConversation={(id) => void openConversation(id)}
        onClose={() => setOpened(undefined)}
      />
    ) : null;
  const section = active
    ? tasksSection(activeTasks, taskClock, {
        activities: runtime[active.id]?.taskActivities,
        onStop: stop,
        onOpen: (taskId) => setOpened({ conversation: active.id, taskId }),
      })
    : undefined;
  return { section, modal };
}

/**
 * Historique d’un agent (AP-15) : ses autres conversations, la plus récente d’abord, chacune avec son état ou l’heure
 * de sa dernière activité. Un clic l’ouvre.
 */
export function HistoryTree({
  history,
  known,
  activeId,
  onOpen,
}: {
  history: readonly ConversationHeader[];
  known: readonly ConversationHeader[];
  activeId: string | null;
  onOpen: (id: string) => unknown;
}) {
  const t = useT();
  const runtime = useAgents((state) => state.runtime);
  const today = useToday();
  const states = new Map(history.map((header) => [header.id, rowState(conversationState(header, runtime[header.id]))]));
  const tree = conversationTree(
    [...history].sort(compareConversations),
    (header) => states.get(header.id) ?? "idle",
    known,
  );
  const toNode = (node: ConversationNode): TreeNode => ({
    id: node.header.id,
    label: node.delegateOf ? t.agent.tree.withRole(node.label, node.delegateOf) : node.label,
    meta: conversationMeta(node, today),
    ...(node.delegates.length ? { children: node.delegates.map(toNode) } : {}),
  });
  return (
    <TreeView
      aria-label={t.agent.thread.history}
      nodes={tree.map(toNode)}
      selectionMode="single"
      selectedIds={activeId ? [activeId] : []}
      onSelectionChange={(ids) => {
        const [picked] = ids;
        if (picked && picked !== activeId) void onOpen(String(picked));
      }}
    />
  );
}

/**
 * Suivi des conversations dans le panneau de droite, repris de `AgentList` de OneApp : toutes les conversations, la
 * plus récemment créée d’abord, chacune avec son état (ou, en veille, l’heure de sa dernière activité) et « Archiver »
 * au survol ; les délégués sous leur coordinatrice, comme dans le menu de gauche (`TreeView`, D-260 de socle-ui) ;
 * puis l’état Git du dossier de travail de la conversation ouverte.
 */
export function ConversationList({
  conversations,
  known = conversations,
  activeId,
  active,
  git = emptyGit,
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
  /** État Git du dossier de travail de la conversation ouverte, lu par la page (`useWorkspaceGit`). */
  git?: GitChanges;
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
  // Le plan de la conversation ouverte est dans ce panneau : la ligne de plan au-dessus de la saisie s’efface.
  useShowsPlanInPanel(active?.id);
  const t = useT();
  const open = useAgents((state) => state.open);
  const runtime = useAgents((state) => state.runtime);
  const today = useToday();
  const states = new Map(
    conversations.map((header) => [header.id, rowState(conversationState(header, runtime[header.id]))]),
  );
  const { section: tasks, modal: taskModal } = useConversationTasks(active, conversations, onOpen ?? open);
  const sorted = [...conversations].sort(compareConversations);
  const attention = sorted.filter(({ id }) => ["attention", "error"].includes(states.get(id) ?? ""));
  const working = sorted.filter(({ id }) => states.get(id) === "working");
  const tree = conversationTree(sorted, (header) => states.get(header.id) ?? "idle", known);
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
                    label: t.agent.archiveNamed(conversationLabel(header)),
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
  const plan = planSection(active?.plan);
  const detailSections: DetailSection[] = active
    ? [
        ...(plan ? [plan] : []),
        {
          id: "conversation-changes",
          title: t.agent.list.changes,
          content: <ChangedFiles conversation={active} git={git} />,
        },
        // Ce que l’agent a lancé en arrière-plan vient après ce qu’il prévoit et ce qu’il a changé.
        ...(tasks ? [tasks] : []),
      ]
    : [];
  // Sans conversation, la liste n’afficherait qu’une phrase « Aucune… » : le suivi n’a pas de section.
  return (
    <>
      <Drawer
        header={{
          title: title ?? t.agent.page.tracking,
          actions: onShowMore ? [{ id: "more", label: t.agent.showMoreConversations, onPress: onShowMore }] : [],
        }}
        sections={conversations.length ? [...listSection, ...detailSections] : []}
        reorderable
        orderKey={orderKey}
        sectionIndicators
        emptyMessage={t.agent.list.none}
      />
      {taskModal}
    </>
  );
}

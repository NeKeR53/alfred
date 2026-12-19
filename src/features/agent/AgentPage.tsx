import { AppWindow, Archive, Bot, Code2, FolderOpen } from "lucide-react";
import { useEffect, useState } from "react";
import { type Action, ActionBar, Alert, EmptyState, NotificationCenter, Stack } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { inTauri, invoke } from "../../lib/native";
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { useShortcut } from "../../shell/shortcuts";
import { isCreator, useShell } from "../../shell/store";
import { ALFRED_AGENT, agentOfConversation, knownAgents, rosterStore, workingAgents } from "../roster/store";
import { AgentChat } from "./AgentChat";
import { openAgentsWindow } from "./agentsWindow";
import { type ConversationGroup, ConversationList, useWorkspaceGit } from "./ConversationList";
import { ConversationViewPanel } from "./ConversationViewPanel";
import { shownView } from "./conversationViews";
import { setCoordinator } from "./delegation";
import type { ConversationHeader } from "./model";
import { listedConversations } from "./pageOrigin";
import { usePreferences } from "./panel/agentPreferences";
import { bindAgentQuestions, useAgents } from "./store";
import { useRenameConversation } from "./useRenameConversation";

/**
 * Archive, puis propose de revenir en arrière ; les conversations archivées se retrouvent dans Réglages › Agents.
 * Comme dans OneApp, l’affichage n’attend ni l’arrêt du travail en cours ni l’enregistrement.
 */
export function useArchiveConversation() {
  const archive = useAgents((state) => state.archive);
  const unarchive = useAgents((state) => state.unarchive);
  return (id: string, title: string) => {
    const t = messages();
    void archive(id).catch((error) =>
      notify({ title: t.agent.page.notArchived, description: errorMessage(error), tone: "error" }),
    );
    notify({
      title: t.agent.page.archived,
      description: t.agent.page.archivedDescription(title),
      tone: "info",
      action: { label: t.common.cancel, run: () => void unarchive(id) },
    });
  };
}

/**
 * Panneau de détail de la page Agent. Fenêtre principale (`withList={false}`) : les détails de la conversation
 * ouverte (modifications), car la sidebar montre déjà les conversations. Fenêtre Agent détachée, sans sidebar :
 * la liste des conversations en plus.
 */
export function ConversationTracking({ withList = true }: { withList?: boolean } = {}) {
  const view = useAgents((state) => shownView(state.activeId ? state.loaded[state.activeId] : undefined));
  const activeId = useAgents((state) => state.activeId);
  // Fenêtre principale : l’onglet d’un élément ouvert par l’agent (`alfred view open`) montre sa vue ; « Détails »,
  // le suivi de la conversation. Seul l’onglet affiché est monté.
  if (!withList && view && activeId) return <ConversationViewPanel conversation={activeId} view={view} />;
  return <ConversationDetails withList={withList} />;
}

function ConversationDetails({ withList }: { withList: boolean }) {
  const t = useT();
  const headers = useAgents((state) => state.headers);
  // Fenêtre détachée, sans menu de gauche : les conversations d’un autre agent qu’Alfred se rangent sous son nom.
  const creator = useShell((state) => isCreator(state));
  const roster = rosterStore.useStore((state) => state.data);
  useRetain(withList ? rosterStore : undefined);
  const working = workingAgents(knownAgents(roster), creator);
  const groupOf = (header: ConversationHeader): ConversationGroup | undefined => {
    const agent = agentOfConversation(header, working);
    if (agent === ALFRED_AGENT) return undefined;
    const name = working.find((known) => known.id === agent)?.name ?? agent;
    return { id: `agent-${agent}`, label: name, icon: <Bot size={16} aria-label={t.roster.agent} /> };
  };
  const activeId = useAgents((state) => state.activeId);
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const visible = listedConversations(headers);
  const git = useWorkspaceGit(conversation);
  const archiveConversation = useArchiveConversation();
  return (
    <ConversationList
      conversations={visible}
      known={headers}
      activeId={activeId}
      active={conversation}
      git={git}
      onArchive={(header) => archiveConversation(header.id, header.title)}
      withList={withList}
      {...(withList ? { groupOf } : {})}
    />
  );
}

/** Actions de la conversation ouverte : dans la barre du haut, ou dans l’en-tête de la fenêtre Agent détachée. */
function useConversationActions({ detached, onRename }: { detached: boolean; onRename: () => void }): Action[] {
  const t = useT();
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const open = useAgents((state) => state.open);
  const create = useAgents((state) => state.create);
  const markUnread = useAgents((state) => state.markUnread);
  const archiveConversation = useArchiveConversation();
  const { textEditor } = usePreferences();

  const openInEditor = async () => {
    if (!conversation?.cwd || !textEditor) return;
    try {
      await invoke("agentWorkspace.openEditor", { command: textEditor.command, path: conversation.cwd });
    } catch (error) {
      notify({ title: t.agent.page.editorFailed, description: errorMessage(error), tone: "error" });
    }
  };
  const openInExplorer = async () => {
    if (!conversation?.cwd) return;
    try {
      await invoke("agentWorkspace.openExplorer", { path: conversation.cwd });
    } catch (error) {
      notify({ title: t.agent.openFailed, description: errorMessage(error), tone: "error" });
    }
  };

  // Un brouillon abandonné ne s’accumule pas : « Nouvelle conversation » réutilise celui qui est ouvert.
  const draft = conversation && !conversation.started ? conversation : undefined;
  const failed = (title: string) => (error: unknown) =>
    notify({ title, description: errorMessage(error), tone: "error" });
  return [
    {
      id: "new",
      label: t.agent.newConversation,
      icon: <Bot size={16} />,
      isDisabled: draft !== undefined,
      onPress: () => void open(create().id),
    },
    {
      id: "editor",
      label: t.agent.page.openInEditor,
      icon: <Code2 size={15} />,
      isHidden: !conversation,
      isDisabled: !conversation?.cwd || !textEditor,
      onPress: () => void openInEditor(),
    },
    {
      id: "explorer",
      label: t.agent.page.openInExplorer,
      icon: <FolderOpen size={15} />,
      isHidden: !conversation,
      isDisabled: !conversation?.cwd,
      onPress: () => void openInExplorer(),
    },
    {
      id: "archive",
      label: t.agent.archiveNamed(conversation?.title ?? ""),
      icon: <Archive size={16} />,
      isHidden: !conversation?.started,
      onPress: () => conversation && archiveConversation(conversation.id, conversation.title),
    },
    {
      id: "window",
      label: t.agent.page.openWindow,
      icon: <AppWindow size={15} />,
      isHidden: detached || !inTauri,
      onPress: () => void openAgentsWindow().catch(failed(t.agent.page.windowNotOpened)),
    },
    {
      id: "rename",
      label: t.common.rename,
      shortcut: "F2",
      isHidden: !conversation?.started,
      onPress: onRename,
    },
    {
      id: "unread",
      label: t.agent.page.markUnread,
      isHidden: !conversation?.started,
      onPress: () => conversation && void markUnread(conversation.id),
    },
    {
      // Une coordinatrice confie des tâches à d’autres agents ; un délégué ne délègue pas.
      id: "coordinator",
      label: conversation?.coordinator ? t.agent.page.stopDelegating : t.agent.page.delegate,
      isHidden: !conversation || Boolean(conversation.parent),
      onPress: () =>
        conversation &&
        void setCoordinator(conversation.id, !conversation.coordinator).catch(failed(t.agent.page.delegateFailed)),
    },
  ];
}

/**
 * Nom de la page Agent dans la barre du haut : celui de la conversation ouverte. L’en-tête, lu en premier, le donne
 * avant que la conversation soit chargée.
 */
export function useAgentTitle(): string {
  // Nom affiché tant qu’aucune conversation n’est ouverte (chargement, échec de lecture).
  const t = useT();
  return useAgents((state) => {
    const { activeId } = state;
    if (!activeId) return t.agent.conversations;
    const title = state.loaded[activeId]?.title ?? state.headers.find((header) => header.id === activeId)?.title;
    return title || t.agent.conversations;
  });
}

/** Actions de la page Agent dans la barre du haut de la fenêtre principale ; le nom s’y change dans un formulaire. */
export function AgentTopBarActions() {
  const t = useT();
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const rename = useRenameConversation(conversation);
  // F2 par défaut, comme « Renommer {titre} » dans OneApp.
  useShortcut("renameConversation", conversation?.started ? () => void rename() : undefined);
  const actions = useConversationActions({ detached: false, onRename: () => void rename() });
  return <ActionBar actions={actions} zone="topbar" subject={t.agent.theConversation} />;
}

/** Page Agent : la conversation ouverte ; ses détails vont dans le panneau de détail (`ConversationTracking`). */
/** `detached` : la page Agent seule, dans sa fenêtre (`agentsWindow.ts`). */
export function AgentPage({ detached = false }: { detached?: boolean } = {}) {
  const t = useT();
  const spacePath = useShell((state) => state.snapshot?.path);
  const headers = useAgents((state) => state.headers);
  const activeId = useAgents((state) => state.activeId);
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const ready = useAgents((state) => state.ready);
  const load = useAgents((state) => state.load);
  const open = useAgents((state) => state.open);
  const create = useAgents((state) => state.create);
  const loadError = useAgents((state) => state.loadError);
  // Fenêtre détachée : l’espace relu au démarrage (`space.snapshot`) peut être en panne. Les conversations déjà
  // affichées restent ; la panne se dit dans un encart, au-dessus de la saisie, comme dans une fenêtre de page.
  const startupError = useShell((state) => (detached ? state.startupError : null));
  const [renaming, setRenaming] = useState(false);
  const git = useWorkspaceGit(conversation);

  /** Sans état d’erreur dans le magasin, l’échec reste signalé par une notification. */
  const reportLoad = (error: unknown) => {
    if (!useAgents.getState().loadError)
      notify({ title: t.agent.conversationsNotLoaded, description: errorMessage(error), tone: "error" });
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: les conversations sont celles de l’espace ouvert.
  useEffect(() => {
    bindAgentQuestions();
    void load().catch(reportLoad);
  }, [load, spacePath]);

  // Fenêtre détachée : F2 met le titre de l’en-tête en édition. Fenêtre principale : `AgentTopBarActions`.
  const actions = useConversationActions({ detached, onRename: () => setRenaming(true) });
  useShortcut(
    "renameConversation",
    detached && conversation?.started && !renaming ? () => setRenaming(true) : undefined,
  );

  const visible = listedConversations(headers);

  // Une conversation est toujours ouverte : la saisie est disponible dès l’arrivée sur la page.
  useEffect(() => {
    if (ready && !activeId) void open(visible[0]?.id ?? create().id);
  }, [ready, activeId, visible, open, create]);

  return (
    <Stack as="section" aria-label={t.agent.agent} direction="row" align="stretch" fill>
      {/* Colonne de la conversation ; dans la fenêtre détachée, son titre et ses actions au-dessus, et le suivi des
        conversations à côté (fenêtre Agent détachée : pas d’AppShell). */}
      <AgentChat
        conversation={conversation}
        title={t.agent.conversations}
        actions={actions}
        // Fenêtre principale : le nom et les actions sont dans la barre du haut (AppShell), sans second en-tête.
        header={detached}
        git={git}
        loading={!ready}
        loadError={Boolean(loadError)}
        onRetryLoad={() => void load().catch(reportLoad)}
        renaming={renaming}
        onRenamingChange={setRenaming}
        toolbarEnd={<NotificationCenter />}
        alerts={
          startupError ? (
            <Alert
              tone="danger"
              title={t.shell.page.spaceNotRead}
              action={{ label: t.shell.page.retry, onPress: () => void useShell.getState().start() }}
            >
              {startupError}
            </Alert>
          ) : undefined
        }
        {...(detached ? { aside: <ConversationTracking />, asideLabel: t.agent.page.tracking } : {})}
        empty={<EmptyState title={t.agent.page.emptyTitle} description={t.agent.page.emptyDescription} />}
      />
    </Stack>
  );
}

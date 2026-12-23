import { AppWindow, Archive, Bot, Code2, FolderOpen } from "lucide-react";
import { lazy, Suspense, useEffect, useState } from "react";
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
import { conversationLabel } from "./agentLabel";
import { openAgentsWindow } from "./agentsWindow";
import { type ConversationGroup, ConversationList } from "./ConversationList";
import { ConversationViewPanel } from "./ConversationViewPanel";
import { fileOf, PROFILE_VIEW, shownView } from "./conversationViews";
import { setCoordinator } from "./delegation";
import type { ConversationHeader } from "./model";
import { listedConversations } from "./pageOrigin";
import { usePreferences } from "./panel/agentPreferences";
import { bindAgentQuestions, useAgents } from "./store";
import { ensureThread, openThread, threadNow } from "./threadActions";
import { useRenameConversation } from "./useRenameConversation";

// Suivi d’une conversation, fiche d’un agent, fichier produit : chargés à leur première ouverture, hors du bundle
// principal.
const AgentActivity = lazy(() => import("./panel/AgentActivity").then((module) => ({ default: module.AgentActivity })));
const AgentProfile = lazy(() => import("./panel/AgentProfile").then((module) => ({ default: module.AgentProfile })));
const PastExchanges = lazy(() => import("./PastExchanges").then((module) => ({ default: module.PastExchanges })));
const FilePanel = lazy(() => import("./panel/FilePanel").then((module) => ({ default: module.FilePanel })));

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
 * Panneau de droite de la page Agent. Fenêtre principale (`withList={false}`) : l’onglet affiché, seul monté. « Suivi »
 * d’abord ; puis un fichier, la fiche de l’agent (`toggleAgentProfile`) ou l’élément d’un module (`alfred view open`).
 * Fenêtre Agent détachée, sans menu : la liste des conversations.
 */
export function ConversationTracking({ withList = true }: { withList?: boolean } = {}) {
  const view = useAgents((state) => shownView(state.activeId ? state.loaded[state.activeId] : undefined));
  const activeId = useAgents((state) => state.activeId);
  if (withList) return <ConversationDetails />;
  const file = view && fileOf(view);
  if (view && activeId && !file && view.view !== PROFILE_VIEW)
    return <ConversationViewPanel conversation={activeId} view={view} />;
  return (
    <Suspense fallback={null}>
      {file && activeId ? (
        <FilePanel key={file} conversation={activeId} path={file} />
      ) : view ? (
        <AgentProfile />
      ) : (
        <AgentActivity />
      )}
    </Suspense>
  );
}

function ConversationDetails() {
  const t = useT();
  const headers = useAgents((state) => state.headers);
  // Fenêtre détachée, sans menu de gauche : les conversations d’un autre agent qu’Alfred se rangent sous son nom.
  const creator = useShell((state) => isCreator(state));
  const roster = rosterStore.useStore((state) => state.data);
  useRetain(rosterStore);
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
  const archiveConversation = useArchiveConversation();
  return (
    <ConversationList
      conversations={visible}
      known={headers}
      activeId={activeId}
      active={conversation}
      onArchive={(header) => archiveConversation(header.id, conversationLabel(header, working))}
      groupOf={groupOf}
    />
  );
}

/** Archives du fil de l’agent de cette conversation (AP-122). */
function archivesOf(
  headers: readonly ConversationHeader[],
  conversation: Pick<ConversationHeader, "agent" | "thread" | "archive"> | undefined,
): ConversationHeader[] {
  if (!conversation?.thread && !conversation?.archive) return [];
  const agent = conversation.agent ?? ALFRED_AGENT;
  return headers.filter((header) => header.archive && !header.archived && (header.agent ?? ALFRED_AGENT) === agent);
}

/** Fenêtre « Échanges passés », ouverte par le menu « ⋯ ». */
function PastExchangesModal({ onClose }: { onClose: () => void }) {
  const headers = useAgents((state) => state.headers);
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const open = useAgents((state) => state.open);
  if (!conversation) return null;
  return (
    <Suspense fallback={null}>
      <PastExchanges
        archives={archivesOf(headers, conversation)}
        activeId={conversation.id}
        onOpen={(id) => {
          onClose();
          void open(id).catch((error: unknown) =>
            notify({ title: messages().agent.openFailed, description: errorMessage(error), tone: "error" }),
          );
        }}
        onClose={onClose}
      />
    </Suspense>
  );
}

/** Actions de la conversation ouverte : dans la barre du haut, ou dans l’en-tête de la fenêtre Agent détachée. */
function useConversationActions({
  detached,
  onRename,
  onPast,
}: {
  detached: boolean;
  onRename: () => void;
  onPast: () => void;
}): Action[] {
  const t = useT();
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const hasPast = useAgents(
    (state) => archivesOf(state.headers, state.activeId ? state.loaded[state.activeId] : undefined).length > 0,
  );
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

  const failed = (title: string) => (error: unknown) =>
    notify({ title, description: errorMessage(error), tone: "error" });
  // Le fil d’un agent (AP-15) ne se renomme, ne s’archive ni ne se marque : il n’a qu’un nom, celui de l’agent. Un
  // ancien échange de son historique garde ces actions ; une archive du fil (AP-122) se lit seulement.
  const past = Boolean(conversation?.started) && !conversation?.thread && !conversation?.archive;
  return [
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
      isHidden: !past,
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
      // Le début du fil, rangé par mois (AP-122) ; sans icône : dans le menu « … ».
      id: "past",
      label: t.agent.page.pastExchanges,
      isHidden: !hasPast,
      onPress: onPast,
    },
    {
      id: "rename",
      label: t.common.rename,
      shortcut: "F2",
      isHidden: !past,
      onPress: onRename,
    },
    {
      id: "unread",
      label: t.agent.page.markUnread,
      isHidden: !past,
      onPress: () => conversation && void markUnread(conversation.id),
    },
    {
      // Une coordinatrice confie des tâches à d’autres agents ; un délégué ne délègue pas.
      id: "coordinator",
      label: conversation?.coordinator ? t.agent.page.stopDelegating : t.agent.page.delegate,
      isHidden: !conversation || Boolean(conversation.parent) || Boolean(conversation.archive),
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
  const t = useT();
  const roster = rosterStore.useStore((state) => state.data);
  const header = useAgents((state) =>
    state.activeId
      ? (state.loaded[state.activeId] ?? state.headers.find(({ id }) => id === state.activeId))
      : undefined,
  );
  // Le fil d’un agent porte son nom (AP-15) ; un ancien échange, le nom de l’agent et le sien. Sans conversation ouverte
  // (chargement, échec de lecture) : Alfred.
  const agent = header?.agent ?? ALFRED_AGENT;
  const name = knownAgents(roster).find((known) => known.id === agent)?.name ?? "Alfred";
  if (!header || header.thread || !header.title) return name;
  return t.agent.thread.pageTitle(name, conversationLabel(header, knownAgents(roster)));
}

/** Actions de la page Agent dans la barre du haut de la fenêtre principale ; le nom s’y change dans un formulaire. */
export function AgentTopBarActions() {
  const t = useT();
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const rename = useRenameConversation(conversation);
  // F2 par défaut, comme « Renommer {titre} » dans OneApp.
  const canRename = conversation?.started && !conversation.thread && !conversation.archive;
  useShortcut("renameConversation", canRename ? () => void rename() : undefined);
  const [pastOpen, setPastOpen] = useState(false);
  const actions = useConversationActions({
    detached: false,
    onRename: () => void rename(),
    onPast: () => setPastOpen(true),
  });
  return (
    <>
      <ActionBar actions={actions} zone="topbar" subject={t.agent.theConversation} />
      {pastOpen ? <PastExchangesModal onClose={() => setPastOpen(false)} /> : null}
    </>
  );
}

/** Page Agent : la conversation ouverte ; ses détails vont dans le panneau de détail (`ConversationTracking`). */
/** Le fil d’un agent n’a pas pu s’ouvrir : la raison, en notification. */
function threadNotOpened(error: unknown) {
  notify({ title: messages().shell.agentZone.notOpened, description: errorMessage(error), tone: "error" });
}

/** `detached` : la page Agent seule, dans sa fenêtre (`agentsWindow.ts`). */
export function AgentPage({ detached = false }: { detached?: boolean } = {}) {
  const t = useT();
  const spacePath = useShell((state) => state.snapshot?.path);
  const activeId = useAgents((state) => state.activeId);
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const ready = useAgents((state) => state.ready);
  const load = useAgents((state) => state.load);
  const open = useAgents((state) => state.open);
  const loadError = useAgents((state) => state.loadError);
  // Fenêtre détachée : l’espace relu au démarrage (`space.snapshot`) peut être en panne. Les conversations déjà
  // affichées restent ; la panne se dit dans un encart, au-dessus de la saisie, comme dans une fenêtre de page.
  const startupError = useShell((state) => (detached ? state.startupError : null));
  const [renaming, setRenaming] = useState(false);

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
  const [pastOpen, setPastOpen] = useState(false);
  const actions = useConversationActions({
    detached,
    onRename: () => setRenaming(true),
    onPast: () => setPastOpen(true),
  });
  useShortcut(
    "renameConversation",
    detached && conversation?.started && !conversation.thread && !conversation.archive && !renaming
      ? () => setRenaming(true)
      : undefined,
  );

  // Un fil est toujours ouvert (AP-15) : celui d’Alfred à l’arrivée sur la page, la saisie disponible tout de suite.
  useEffect(() => {
    if (!ready || activeId) return;
    // Sans attente quand c’est possible (fil marqué, ou aucun échange) : la page s’affiche en un seul passage.
    const now = threadNow(ALFRED_AGENT);
    if (now) void open(now);
    else
      void ensureThread(ALFRED_AGENT)
        .then((id) => (useAgents.getState().activeId ? undefined : open(id)))
        .catch(threadNotOpened);
  }, [ready, activeId, open]);
  // Ancien échange de l’historique : il le dit, et ramène au fil de son agent.
  const pastOf = conversation?.started && !conversation.thread ? (conversation.agent ?? ALFRED_AGENT) : undefined;
  const roster = rosterStore.useStore((state) => state.data);
  const pastName = pastOf ? (knownAgents(roster).find((known) => known.id === pastOf)?.name ?? "Alfred") : undefined;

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
          ) : pastOf && pastName ? (
            <Alert
              tone="info"
              title={t.agent.thread.pastTitle(pastName)}
              action={{
                label: t.agent.thread.backToThread,
                onPress: () => void openThread(pastOf).catch(threadNotOpened),
              }}
            >
              {t.agent.thread.pastDescription}
            </Alert>
          ) : undefined
        }
        {...(detached ? { aside: <ConversationTracking />, asideLabel: t.agent.page.tracking } : {})}
        empty={<EmptyState title={t.agent.page.emptyTitle} description={t.agent.page.emptyDescription} />}
      />
      {pastOpen ? <PastExchangesModal onClose={() => setPastOpen(false)} /> : null}
    </Stack>
  );
}

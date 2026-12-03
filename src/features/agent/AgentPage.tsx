import { AppWindow, Archive, Bot, Code2, FolderOpen } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { type Action, ActionBar, EmptyState, NotificationCenter, useOpenForm } from "socle-ui";
import { inTauri, invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { useShortcut } from "../../shell/shortcuts";
import { useShell } from "../../shell/store";
import { AgentChat } from "./AgentChat";
import { openAgentsWindow } from "./agentsWindow";
import { ConversationList, useWorkspaceGit } from "./ConversationList";
import { setCoordinator } from "./delegation";
import { type ConversationHeader, MAX_TITLE_LENGTH } from "./model";
import { usePreferences } from "./panel/agentPreferences";
import { bindAgentQuestions, useAgents } from "./store";
import "./agent.css";

/** Nom affiché tant qu’aucune conversation n’est ouverte (chargement, échec de lecture). */
const NO_CONVERSATION = "Conversations";

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Conversations montrées dans le suivi : commencées et non archivées. */
const visibleConversations = (headers: readonly ConversationHeader[]) =>
  headers.filter((header) => !header.archived && header.started);

/**
 * Archive, puis propose de revenir en arrière ; les conversations archivées se retrouvent dans Réglages › Agents.
 * Comme dans OneApp, l’affichage n’attend ni l’arrêt du travail en cours ni l’enregistrement.
 */
export function useArchiveConversation() {
  const archive = useAgents((state) => state.archive);
  const unarchive = useAgents((state) => state.unarchive);
  return (id: string, title: string) => {
    void archive(id).catch((error) =>
      notify({ title: "Conversation non archivée", description: errorText(error), tone: "error" }),
    );
    notify({
      title: "Conversation archivée",
      description: `${title} · retrouvez-la dans Réglages, onglet Agent.`,
      tone: "info",
      action: { label: "Annuler", run: () => void unarchive(id) },
    });
  };
}

/**
 * Panneau de détail de la page Agent. Fenêtre principale (`withList={false}`) : les détails de la conversation
 * ouverte (modifications), car la sidebar montre déjà les conversations. Fenêtre Agent détachée, sans sidebar :
 * la liste des conversations en plus.
 */
export function ConversationTracking({ withList = true }: { withList?: boolean } = {}) {
  const headers = useAgents((state) => state.headers);
  const activeId = useAgents((state) => state.activeId);
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const visible = useMemo(() => visibleConversations(headers), [headers]);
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
    />
  );
}

/** Actions de la conversation ouverte : dans la barre du haut, ou dans l’en-tête de la fenêtre Agent détachée. */
function useConversationActions({ detached, onRename }: { detached: boolean; onRename: () => void }): Action[] {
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
      notify({ title: "Ouverture dans l’éditeur impossible", description: errorText(error), tone: "error" });
    }
  };
  const openInExplorer = async () => {
    if (!conversation?.cwd) return;
    try {
      await invoke("agentWorkspace.openExplorer", { path: conversation.cwd });
    } catch (error) {
      notify({ title: "Ouverture impossible", description: errorText(error), tone: "error" });
    }
  };

  // Un brouillon abandonné ne s’accumule pas : « Nouvelle conversation » réutilise celui qui est ouvert.
  const draft = conversation && !conversation.started ? conversation : undefined;
  const failed = (title: string) => (error: unknown) => notify({ title, description: errorText(error), tone: "error" });
  return [
    {
      id: "new",
      label: "Nouvelle conversation",
      icon: <Bot size={16} />,
      isDisabled: draft !== undefined,
      onPress: () => void open(create().id),
    },
    {
      id: "editor",
      label: "Ouvrir le dossier dans l’éditeur",
      icon: <Code2 size={15} />,
      isHidden: !conversation,
      isDisabled: !conversation?.cwd || !textEditor,
      onPress: () => void openInEditor(),
    },
    {
      id: "explorer",
      label: "Ouvrir le dossier dans l’explorateur",
      icon: <FolderOpen size={15} />,
      isHidden: !conversation,
      isDisabled: !conversation?.cwd,
      onPress: () => void openInExplorer(),
    },
    {
      id: "archive",
      label: `Archiver ${conversation?.title ?? ""}`,
      icon: <Archive size={16} />,
      isHidden: !conversation?.started,
      onPress: () => conversation && archiveConversation(conversation.id, conversation.title),
    },
    {
      id: "window",
      label: "Ouvrir la page Agent dans une fenêtre",
      icon: <AppWindow size={15} />,
      isHidden: detached || !inTauri,
      onPress: () => void openAgentsWindow().catch(failed("Fenêtre Agent non ouverte")),
    },
    {
      id: "rename",
      label: "Renommer",
      shortcut: "F2",
      isHidden: !conversation?.started,
      onPress: onRename,
    },
    {
      id: "unread",
      label: "Marquer comme non lue",
      isHidden: !conversation?.started,
      onPress: () => conversation && void markUnread(conversation.id),
    },
    {
      // Une coordinatrice confie des tâches à d’autres agents ; un délégué ne délègue pas.
      id: "coordinator",
      label: conversation?.coordinator ? "Ne plus répartir le travail" : "Répartir le travail entre des agents",
      isHidden: !conversation || Boolean(conversation.parent),
      onPress: () =>
        conversation &&
        void setCoordinator(conversation.id, !conversation.coordinator).catch(failed("Répartition impossible")),
    },
  ];
}

/**
 * Nom de la page Agent dans la barre du haut : celui de la conversation ouverte. L’en-tête, lu en premier, le donne
 * avant que la conversation soit chargée.
 */
export function useAgentTitle(): string {
  return useAgents((state) => {
    const { activeId } = state;
    if (!activeId) return NO_CONVERSATION;
    const title = state.loaded[activeId]?.title ?? state.headers.find((header) => header.id === activeId)?.title;
    return title || NO_CONVERSATION;
  });
}

/** Actions de la page Agent dans la barre du haut de la fenêtre principale ; le nom s’y change dans un formulaire. */
export function AgentTopBarActions() {
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const openForm = useOpenForm();
  const renaming = useRef(false);
  const rename = async () => {
    if (!conversation || renaming.current) return;
    renaming.current = true;
    const { id, title } = conversation;
    try {
      await openForm({
        title: `Renommer « ${title} »`,
        fields: [
          {
            name: "title",
            label: "Nom de la conversation",
            autoComplete: "off",
            isRequired: true,
            maxLength: MAX_TITLE_LENGTH,
          },
        ],
        initialValues: { title },
        submitLabel: "Renommer",
        onSubmit: async (values) => {
          const next = String(values.title ?? "").trim();
          if (next && next !== title) await useAgents.getState().rename(id, next);
        },
      });
    } finally {
      renaming.current = false;
    }
  };
  // F2 par défaut, comme « Renommer {titre} » dans OneApp.
  useShortcut("renameConversation", conversation?.started ? () => void rename() : undefined);
  const actions = useConversationActions({ detached: false, onRename: () => void rename() });
  return <ActionBar actions={actions} zone="topbar" subject="la conversation" />;
}

/** Page Agent : la conversation ouverte ; ses détails vont dans le panneau de détail (`ConversationTracking`). */
/** `detached` : la page Agent seule, dans sa fenêtre (`agentsWindow.ts`). */
export function AgentPage({ detached = false }: { detached?: boolean } = {}) {
  const spacePath = useShell((state) => state.snapshot?.path);
  const headers = useAgents((state) => state.headers);
  const activeId = useAgents((state) => state.activeId);
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const ready = useAgents((state) => state.ready);
  const load = useAgents((state) => state.load);
  const open = useAgents((state) => state.open);
  const create = useAgents((state) => state.create);
  const loadError = useAgents((state) => state.loadError);
  const [renaming, setRenaming] = useState(false);
  const git = useWorkspaceGit(conversation);

  /** Sans état d’erreur dans le magasin, l’échec reste signalé par une notification. */
  const reportLoad = (error: unknown) => {
    if (!useAgents.getState().loadError)
      notify({ title: "Conversations non chargées", description: errorText(error), tone: "error" });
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

  const visible = useMemo(() => visibleConversations(headers), [headers]);

  // Une conversation est toujours ouverte : la saisie est disponible dès l’arrivée sur la page.
  useEffect(() => {
    if (ready && !activeId) void open(visible[0]?.id ?? create().id);
  }, [ready, activeId, visible, open, create]);

  return (
    <section className="agents-page" aria-label="Agent">
      {/* Colonne de la conversation ; dans la fenêtre détachée, son titre et ses actions au-dessus, et le suivi des
        conversations à côté. */}
      <div className="agents-page__lead">
        <AgentChat
          conversation={conversation}
          title={NO_CONVERSATION}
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
          empty={
            <EmptyState
              title="Que puis-je faire pour vous ?"
              description="Dites-moi ce dont vous avez besoin : je le mets en place et je vous dis où le trouver."
            />
          }
        />
      </div>
      {detached ? (
        // Fenêtre Agent détachée : pas d’AppShell, le suivi reste à côté de la conversation.
        <aside className="agents-page__side" aria-label="Suivi des conversations">
          <ConversationTracking />
        </aside>
      ) : null}
    </section>
  );
}

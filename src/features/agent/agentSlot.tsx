/** Conversations placées par une page (`AgentConversation` du SDK) : mêmes vues que la page Agent, dans la coquille. */
import { Archive, Bot, ExternalLink, History, Pencil, Plus } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { type Action, ActionBar, Button, EmptyState, Modal, Stack, TextInput } from "socle-ui";
import { messages, useT } from "../../i18n";
import { AlfredError, invoke } from "../../lib/native";
import { setAgentPageBar } from "../../shell/agentPageBar";
import type { AgentSlot } from "../../shell/agentSlots";
import { declaredReference, type FrameIdentity } from "../../shell/frameBridge";
import { notify } from "../../shell/notifications";
import { useShortcut } from "../../shell/shortcuts";
import { useShell } from "../../shell/store";
import { AgentChat } from "./AgentChat";
import { useArchiveConversation } from "./AgentPage";
import { ConversationList, useWorkspaceGit } from "./ConversationList";
import type { Autonomy } from "./harness";
import { type ConversationHeader, MAX_TITLE_LENGTH, pageDocumentOf } from "./model";
import { moduleRule } from "./moduleModel";
import { loadPageChoice } from "./pageChoices";
import { pageConversations, SHOWN_CONVERSATIONS, useHarnessAlert } from "./pageConversations";
import { declaredModel, pageAgentModelOf } from "./pageModel";
import { useAgentPreferences } from "./panel/agentPreferences";
import { bindAgentQuestions, useAgents } from "./store";
import { conversationState } from "./summary";
import { useRenameConversation } from "./useRenameConversation";

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Page (ou page hôte d’un panneau) à qui appartiennent les conversations. */
export const slotPage = (identity: FrameIdentity) => identity.host ?? identity.reference;

const subjectOf = (identity: FrameIdentity) => ({
  kind: identity.kind === "panel" ? "panel" : "page",
  module: identity.module,
  reference: slotPage(identity).replace(/@[^@/]*$/, "") || declaredReference(identity),
});

function requirePage(identity: FrameIdentity) {
  if (identity.kind === "function" || identity.capture)
    throw new AlfredError({ message: "Une conversation se place dans une page ou son panneau." });
}

/** Conversations de la page, vérifiées par le cœur : celles qu’elle a créées, et leurs reprises. */
async function mine(identity: FrameIdentity): Promise<Set<string>> {
  return new Set(await invoke<string[]>("frame.agents.mine", { subject: subjectOf(identity) }));
}

async function loaded() {
  bindAgentQuestions();
  const agents = useAgents.getState();
  if (!agents.ready) await agents.load();
  const { loadError } = useAgents.getState();
  if (loadError) throw new AlfredError({ message: loadError });
}

/** `agents.create` : conversation vide, dont le cœur fige l’agent. Rien n’est accordé avant le premier message. */
export async function createPageConversation(identity: FrameIdentity, params: Record<string, unknown>) {
  requirePage(identity);
  const spec = params.spec && typeof params.spec === "object" ? (params.spec as Record<string, unknown>) : {};
  const declared = declaredModel(spec);
  await loaded();
  const page = slotPage(identity);
  const saved = await loadPageChoice(page);
  const preferences = useAgentPreferences.getState();
  if (preferences.status === "idle") await preferences.load();
  const choice = pageAgentModelOf(
    useAgents.getState().defaults,
    useAgentPreferences.getState().values.pageModel,
    saved,
    declared,
    await moduleRule(identity.module),
  );
  const suggestions = Array.isArray(spec.suggestions) ? spec.suggestions.map(String).slice(0, 4) : [];
  const document = params.document === undefined ? undefined : pageDocumentOf(params.document);
  if (params.document !== undefined && !document)
    throw new AlfredError({
      message: "Le document d’une conversation demande un identifiant (`id`, 200 caractères au plus).",
    });
  const conversation = useAgents.getState().create({
    provider: choice.provider,
    model: choice.model,
    effort: choice.effort,
    cwd: "",
    autonomy: "strict",
    origin: {
      reference: page,
      title: pageTitle(page),
      agent: true,
      ...(suggestions.length ? { suggestions } : {}),
      ...(document ? { document } : {}),
    },
  });
  try {
    const { autonomy } = await invoke<{ autonomy: Autonomy }>("frame.agents.define", {
      subject: subjectOf(identity),
      conversation: conversation.id,
      spec,
    });
    // Un modèle « Par défaut » choisi reste le défaut ; l’écriture garde la conversation après un redémarrage.
    useAgents.getState().update(conversation.id, { autonomy, model: choice.model, effort: choice.effort });
  } catch (error) {
    await useAgents.getState().remove(conversation.id);
    throw error;
  }
  return { id: conversation.id };
}

function pageTitle(reference: string): string {
  const snapshot = useShell.getState().snapshot;
  const pages = snapshot?.sections.flatMap((section) => section.pages) ?? [];
  return pages.find((page) => page.reference === reference)?.title ?? reference;
}

/**
 * `agents.list` : ni titre ni texte, la page ne lit pas ce que l’utilisateur écrit ; seulement le document qu’elle a
 * donné elle-même. `document` : les conversations de ce document seulement.
 */
export async function listPageConversations(identity: FrameIdentity, params: Record<string, unknown> = {}) {
  requirePage(identity);
  await loaded();
  const own = await mine(identity);
  const { headers, runtime } = useAgents.getState();
  const document = typeof params.document === "string" ? params.document : undefined;
  return headers
    .filter((header) => own.has(header.id) && !header.archived)
    .filter((header) => document === undefined || header.origin?.document?.id === document)
    .sort((left, right) => right.updatedAt - left.updatedAt)
    .map((header) => ({
      id: header.id,
      state: conversationState(header, runtime[header.id]),
      started: header.started,
      createdAt: header.createdAt,
      updatedAt: header.updatedAt,
      ...(header.origin?.document ? { document: { ...header.origin.document } } : {}),
    }));
}

/** `agents.open` : la conversation s’affiche dans la page Agent. */
export async function openPageConversation(identity: FrameIdentity, params: Record<string, unknown>) {
  requirePage(identity);
  const id = String(params.id ?? "");
  if (!(await mine(identity)).has(id)) throw new AlfredError({ message: "Cette conversation n’est pas à cette page." });
  await useAgents.getState().show(id);
  return null;
}

/** Vérifie auprès du cœur que la conversation est à la page ; `undefined` tant qu’il n’a pas répondu. */
function useOwned(identity: FrameIdentity, conversation: string | undefined) {
  const [state, setState] = useState<{ id?: string; owned?: boolean; error?: string }>({});
  // biome-ignore lint/correctness/useExhaustiveDependencies: l’identité est un objet stable, sa page ne change pas.
  useEffect(() => {
    if (!conversation) return;
    let active = true;
    mine(identity).then(
      (own) => active && setState({ id: conversation, owned: own.has(conversation) }),
      (error) => active && setState({ id: conversation, error: errorText(error) }),
    );
    return () => {
      active = false;
    };
  }, [conversation, slotPage(identity)]);
  return state.id === conversation ? state : {};
}

function SlotConversation({
  identity,
  slot,
  shown,
  onAction,
}: {
  identity: FrameIdentity;
  slot: AgentSlot;
  shown: boolean;
  onAction: (action: SlotAction) => void;
}) {
  const t = useT();
  const [history, setHistory] = useState(false);
  const id = slot.conversation ?? "";
  const ready = useAgents((state) => state.ready);
  const loadError = useAgents((state) => state.loadError);
  const load = useAgents((state) => state.load);
  const known = useAgents((state) => state.headers.some((header) => header.id === id));
  const stored = useAgents((state) => state.loaded[id]);
  const ensureLoaded = useAgents((state) => state.ensureLoaded);
  const show = useAgents((state) => state.show);
  const update = useAgents((state) => state.update);
  const send = useAgents((state) => state.send);
  const showEmbedded = useShell((state) => state.showEmbedded);
  const archive = useArchiveConversation();
  const owned = useOwned(identity, slot.conversation);
  // Rien n’est montré avant que le cœur ait dit que la conversation est à cette page.
  const conversation = owned.owned ? stored : undefined;
  const [renaming, setRenaming] = useState(false);
  const git = useWorkspaceGit(shown ? conversation : undefined);
  const alert = useHarnessAlert(conversation);
  useEffect(() => {
    if (!ready)
      void loaded().catch((error) =>
        notify({ title: t.agent.conversationsNotLoaded, description: errorText(error), tone: "error" }),
      );
  }, [ready, t]);
  useEffect(() => {
    // Lue tout de suite, en même temps que la liste des conversations et la vérification du cœur : rien n’en est
    // montré avant que le cœur ait dit qu’elle est à la page. Avant, la lecture attendait les deux, l’une après l’autre.
    if (id) void ensureLoaded(id);
  }, [id, ensureLoaded]);
  // Dossier prévu : connu sans toucher au disque, vérifié par le cœur au premier message.
  const waiting = owned.owned && conversation && !conversation.started && !conversation.cwd;
  const reference = conversation?.origin?.reference;
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (!waiting || !reference) return;
    let active = true;
    invoke<{ cwd: string; problem: string | null } | null>("agentPages.prepare", { reference, conversation: id }).then(
      (prepared) => {
        if (!active || !prepared) return;
        setProblem(prepared.problem);
        const latest = useAgents.getState().loaded[id];
        if (prepared.cwd && latest?.origin && !latest.started && !latest.cwd)
          update(id, { cwd: prepared.cwd, origin: { ...latest.origin, cwd: prepared.cwd } });
      },
      (error) => active && setProblem(errorText(error)),
    );
    return () => {
      active = false;
    };
  }, [waiting, reference, id, update]);
  useEffect(() => {
    if (!shown || !owned.owned) return;
    showEmbedded(id, true);
    return () => showEmbedded(id, false);
  }, [shown, owned.owned, id, showEmbedded]);
  const unread = conversation?.unread;
  useEffect(() => {
    if (shown && unread) update(id, { unread: false });
  }, [shown, unread, id, update]);

  // Seule conversation de la page, en pleine page : son nom et ses actions montent dans la barre du haut, comme ceux
  // d’une page agent ; le nom se change dans un formulaire (F2).
  const topbar = Boolean(slot.topbar) && identity.kind === "page";
  const rename = useRenameConversation(conversation);
  const latest = useRef(rename);
  latest.current = rename;
  const latestActions = useRef<Action[]>([]);
  useShortcut("renameConversation", topbar && shown && conversation?.started ? () => void rename() : undefined);
  const barTitle = conversation?.title;
  const started = Boolean(conversation?.started);
  // biome-ignore lint/correctness/useExhaustiveDependencies: la barre ne change qu’avec ce qu’elle montre ; un clic exécute la version courante.
  useLayoutEffect(() => {
    if (!topbar || !shown || !owned.owned) return;
    const current = () => latestActions.current;
    const actions = current().map((action) => ({
      ...action,
      onPress: () =>
        current()
          .find((candidate) => candidate.id === action.id)
          ?.onPress?.(),
    }));
    return setAgentPageBar(slotPage(identity), { title: barTitle, actions });
  }, [topbar, shown, owned.owned, barTitle, started, id, t]);

  if (owned.error) return <EmptyState size="compact" title={t.agent.slot.notVerified} description={owned.error} />;
  if (owned.owned === false || (ready && owned.owned && !known))
    return <EmptyState size="compact" title={t.agent.slot.notFound} description={t.agent.slot.notFoundDescription} />;
  // Toute conversation de page se gère depuis sa vue : en commencer une autre (même agent, même document), ou
  // reprendre une ancienne dans l’historique de la page. Tenue par Alfred, la page crée la nouvelle ; sinon Alfred la
  // crée sur le modèle de celle-ci, et la page la reçoit par `onOpen`.
  const managing: Action[] = [
    {
      id: "new",
      label: t.agent.newConversation,
      icon: <Plus size={16} />,
      isHidden: !conversation?.started,
      onPress: () =>
        slot.managed
          ? onAction({ create: true })
          : void startLike(id).catch((error) =>
              notify({ title: t.agent.newConversation, description: errorText(error), tone: "error" }),
            ),
    },
    {
      id: "history",
      label: t.agent.modulePage.pageConversations,
      icon: <History size={16} />,
      onPress: () => setHistory(true),
    },
  ];
  const actions: Action[] = [
    ...managing,
    {
      id: "open",
      label: t.agent.openInAgentPage,
      icon: <ExternalLink size={15} />,
      isHidden: !conversation?.started,
      onPress: () => void show(id),
    },
    {
      id: "archive",
      label: t.agent.archiveNamed(conversation?.title ?? ""),
      icon: <Archive size={16} />,
      isHidden: !conversation?.started,
      onPress: () => conversation && archive(id, conversation.title),
    },
    {
      id: "rename",
      label: topbar ? t.agent.renameConversation : t.common.rename,
      ...(topbar ? { shortcut: "F2" } : {}),
      isHidden: !conversation?.started,
      onPress: () => (topbar ? void latest.current() : setRenaming(true)),
    },
  ];
  latestActions.current = actions;
  return (
    <>
      {history ? (
        <Modal
          isOpen
          onOpenChange={(open) => !open && setHistory(false)}
          title={t.agent.modulePage.pageConversations}
          size="lg"
        >
          <SlotList
            identity={identity}
            slot={{
              ...slot,
              kind: "list",
              conversation: undefined,
              document: undefined,
              selected: id,
              canCreate: false,
            }}
            onAction={(action) => {
              setHistory(false);
              onAction(action);
            }}
          />
        </Modal>
      ) : null}
      <AgentChat
        conversation={conversation}
        title={t.agent.conversation}
        actions={actions}
        header={!topbar}
        git={git}
        loading={!conversation}
        loadError={Boolean(loadError)}
        onRetryLoad={() => void load()}
        renaming={renaming}
        onRenamingChange={setRenaming}
        shown={shown}
        quiet
        embedded={slot.fill ? "page" : "container"}
        placeholder={t.agent.modulePage.placeholder}
        alerts={
          problem ? <EmptyState size="compact" title={t.agent.slot.folderToGrant} description={problem} /> : alert
        }
        empty={
          <EmptyState
            title={conversation?.origin?.title ?? t.agent.conversation}
            description={t.agent.modulePage.askQuestion}
            suggestions={conversation?.origin?.suggestions?.map((text, index) => ({
              id: String(index),
              label: text,
              onPress: () =>
                void send(id, { text, attachments: [], contexts: [] }).catch((error) =>
                  notify({ title: t.agent.transcript.notSent, description: errorText(error), tone: "error" }),
                ),
            }))}
          />
        }
      />
    </>
  );
}

/**
 * Nouvelle conversation de la page sur le modèle de `from` : même agent (figé par le cœur, repris par
 * `agentPages.inherit`), même modèle et même document, vide. La page la reçoit par `onOpen` d’`AgentConversation`.
 */
export async function startLike(from: string): Promise<string> {
  const source = useAgents.getState().loaded[from];
  if (!source?.origin?.agent) throw new AlfredError({ message: messages().agent.slot.notFound });
  const { cwd: _cwd, ...origin } = source.origin;
  const created = useAgents.getState().create({
    provider: source.provider,
    model: source.model,
    effort: source.effort,
    cwd: "",
    autonomy: source.autonomy,
    origin,
  });
  try {
    await invoke("agentPages.inherit", { from, to: created.id });
  } catch (error) {
    await useAgents.getState().remove(created.id);
    throw error;
  }
  // L’écriture garde la conversation après un redémarrage, comme une conversation créée par la page.
  useAgents.getState().update(created.id, { autonomy: source.autonomy });
  useShell.getState().showPageConversation(source.origin.reference, created.id, from);
  return created.id;
}

function RenameModal({ header, onClose }: { header: ConversationHeader; onClose: () => void }) {
  const t = useT();
  const rename = useAgents((state) => state.rename);
  const [title, setTitle] = useState(header.title);
  return (
    <Modal
      isOpen
      onOpenChange={(open) => !open && onClose()}
      title={t.agent.renameConversation}
      size="sm"
      footer={
        <>
          <Button onPress={onClose}>{t.common.cancel}</Button>
          <Button
            variant="primary"
            isDisabled={!title.trim()}
            onPress={() => {
              void rename(header.id, title);
              onClose();
            }}
          >
            {t.common.rename}
          </Button>
        </>
      }
    >
      <TextInput label={t.agent.slot.name} value={title} onChange={setTitle} maxLength={MAX_TITLE_LENGTH} autoFocus />
    </Modal>
  );
}

function SlotList({
  identity,
  slot,
  onAction,
}: {
  identity: FrameIdentity;
  slot: AgentSlot;
  onAction: (action: SlotAction) => void;
}) {
  const t = useT();
  const headers = useAgents((state) => state.headers);
  const ready = useAgents((state) => state.ready);
  const archive = useArchiveConversation();
  const page = slotPage(identity);
  const [own, setOwn] = useState<Set<string>>();
  const [error, setError] = useState<string>();
  const [renaming, setRenaming] = useState<ConversationHeader>();
  const [limit, setLimit] = useState(SHOWN_CONVERSATIONS);
  const candidates = useMemo(
    () =>
      pageConversations(headers, page).filter(
        (header) => slot.document === undefined || header.origin?.document?.id === slot.document,
      ),
    [headers, page, slot.document],
  );
  const count = candidates.length;
  useEffect(() => {
    if (!ready) void loaded().catch((failure) => setError(errorText(failure)));
  }, [ready]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `count` relit quand une conversation est ajoutée ou reprise.
  useEffect(() => {
    let active = true;
    mine(identity).then(
      (next) => {
        if (!active) return;
        setOwn(next);
        setError(undefined);
      },
      (failure) => active && setError(errorText(failure)),
    );
    return () => {
      active = false;
    };
  }, [page, count]);
  const listed = useMemo(() => candidates.filter((header) => own?.has(header.id)), [candidates, own]);
  if (error && !own) return <EmptyState size="compact" title={t.agent.slot.notRead} description={error} />;
  return (
    <Stack fill scroll>
      {slot.canCreate ? (
        <ActionBar
          zone="section"
          subject={t.agent.theConversations}
          actions={[
            {
              id: "new",
              label: t.agent.newConversation,
              icon: <Bot size={16} />,
              onPress: () => onAction({ create: true }),
            },
          ]}
        />
      ) : null}
      <ConversationList
        conversations={listed.slice(0, limit)}
        onShowMore={listed.length > limit ? () => setLimit(limit + SHOWN_CONVERSATIONS) : undefined}
        known={headers}
        activeId={slot.selected ?? null}
        title={t.agent.conversations}
        orderKey="agent-slot"
        onOpen={(id) => {
          const document = headers.find((header) => header.id === id)?.origin?.document?.id;
          onAction(document ? { open: id, document } : { open: id });
        }}
        // Toutes les conversations de la page : rangées par document, pour reprendre un document avec la sienne.
        groupOf={slot.document === undefined ? documentGroup : undefined}
        onArchive={(header) => archive(header.id, header.title)}
        rowActions={(header) => [
          { id: "rename", label: t.common.rename, icon: <Pencil size={14} />, onPress: () => setRenaming(header) },
        ]}
      />
      {renaming ? <RenameModal header={renaming} onClose={() => setRenaming(undefined)} /> : null}
    </Stack>
  );
}

/** Ce que la liste demande à la page : ouvrir une conversation (et son document), ou en créer une. */
export type SlotAction = { open?: string; document?: string; create?: true };

const documentGroup = (header: ConversationHeader) => {
  const document = header.origin?.document;
  return document ? { id: document.id, label: document.title } : undefined;
};

export function AgentSlotView({
  identity,
  slot,
  shown,
  onAction,
}: {
  identity: FrameIdentity;
  slot: AgentSlot;
  shown: boolean;
  onAction: (action: SlotAction) => void;
}) {
  return slot.kind === "list" ? (
    <SlotList identity={identity} slot={slot} onAction={onAction} />
  ) : (
    <SlotConversation key={slot.conversation} identity={identity} slot={slot} shown={shown} onAction={onAction} />
  );
}

/**
 * Panneau de droite d’un agent (AP-17, docs/agents-et-pastille.md), sur `ProfilePanel` de socle-ui (D-703) : un en-tête à
 * la couleur d’accent (qui il est, sa mission, sa session), puis trois vues : « En cours », « Profil », « Historique ».
 *
 * L’état se dit en mots, sans point ni pastille ; une section vide n’est pas montrée ; une section en panne le dit,
 * jamais une absence. Chemin de chargement : `agentPanelData.ts`. Le panneau n’est monté qu’ouvert (AppShell), et seule
 * la vue affichée l’est : Git n’est lu que dans la vue qui montre les modifications.
 */
import {
  Activity,
  ArrowLeftRight,
  BookOpen,
  Bot,
  Clock,
  FileDiff,
  Folder,
  MessageCircleQuestion,
  Plug,
  Shield,
  Sparkles,
  Workflow,
  Wrench,
} from "lucide-react";
import { lazy, type ReactNode, Suspense, useEffect, useRef, useState } from "react";
import { FormattedValue, Link, type ProfileItem, ProfilePanel, Stack, Text } from "socle-ui";
import { useStore } from "zustand";
import { useShallow } from "zustand/react/shallow";
import { messages, useT } from "../../../i18n";
import { localNumber } from "../../../i18n/format";
import { errorMessage } from "../../../lib/errors";
import { onNativeEvent } from "../../../lib/native";
import { useRetain } from "../../../shell/domainStore";
import { notify } from "../../../shell/notifications";
import { isCreator, useShell } from "../../../shell/store";
import type { AutomationItem } from "../../automations/api";
import { type Automation, fromSpace } from "../../automations/model";
import { automationsStore } from "../../automations/store";
import { resumeWithAgent } from "../../automations/supervision";
import { asView, type PillActivity, stopActivity } from "../../pill/activities";
import { pillWaitingStore } from "../../pill/waiting";
import { folderLabel, useAgentFolders } from "../../roster/AgentFolders";
import { AgentIcon } from "../../roster/agentIcon";
import { openAgentCard } from "../../roster/editRequest";
import {
  ALFRED_AGENT,
  agentOfConversation,
  BUILDER_AGENT,
  builtInAgents,
  knownAgents,
  type RosterAgent,
  rosterStore,
  workingAgents,
} from "../../roster/store";
import { changesValue, HistoryTree, useConversationTasks, useSpaceChanges, useWorkspaceGit } from "../ConversationList";
import { conversationLabel } from "../conversationTree";
import { PROVIDER_LABEL } from "../harness/types";
import { formatDateTimeShort } from "../lib/delivery";
import type { Conversation, ConversationHeader } from "../model";
import { listedConversations } from "../pageOrigin";
import { useShowsPlanInPanel } from "../planPanel";
import { useAgents } from "../store";
import { historyOf, MAX_SESSION_TURNS, sessionHoursOf } from "../thread";
import {
  type AgentPanelData,
  agentPanelStore,
  type ExchangeLine,
  failed,
  outsideLevel,
  sandboxOf,
  sessionFill,
  value,
} from "./agentPanelData";
import { useAgentPreferences } from "./agentPreferences";
import { planSection } from "./PlanSteps";

type Labels = ReturnType<typeof useT>["agentPanel"];

// Le carnet (et le rendu Markdown) ne se charge qu’à son ouverture.
const NotebookModal = lazy(() => import("./NotebookModal").then((module) => ({ default: module.NotebookModal })));

/** « 1,2 M » : un grand compte tient dans sa colonne. */
const compactNumber = localNumber({ notation: "compact", maximumFractionDigits: 1 });

/** Panne d’une section, dite dans la section. */
function Failure({ reason }: { reason: string }) {
  return (
    <Stack role="alert">
      <Text tone="danger">{messages().agentPanel.failed(reason)}</Text>
    </Stack>
  );
}

function Reading() {
  return (
    <Stack role="status">
      <Text tone="muted">{messages().common.loading}</Text>
    </Stack>
  );
}

const OUTSIDE_ACCESS = { free: "servicesFree", drafts: "servicesDrafts", asks: "servicesAsk" } as const;

// ---------------------------------------------------------------------------------------------------------------
// Lignes et sections
// ---------------------------------------------------------------------------------------------------------------

/** « Claude Code · sonnet · Écrire dans son dossier » : ce que le fil utilise, sinon la fiche. */
function settingsOf(card: RosterAgent, thread: ConversationHeader | undefined) {
  return {
    provider: thread?.provider ?? card.provider ?? undefined,
    model: thread?.model ?? card.model ?? undefined,
    autonomy: thread?.autonomy ?? (card.withoutAsking.includes("espace") ? ("workspace" as const) : ("ask" as const)),
  };
}

/**
 * Une automatisation du panneau : son état en mots, son dernier échec ; au dépli, son déclencheur, son responsable quand
 * c’est un autre agent (elle lance celui-ci, A-25) et « Reprendre avec <agent> » après un passage (A-31).
 */
function triggerItem(
  p: Labels,
  automation: Automation,
  card: RosterAgent,
  nameOf: (id: string) => string,
): ProfileItem {
  const when = (at: string | null) => (at ? formatDateTimeShort(Date.parse(at)) : "");
  const s = p.triggers.statuses;
  const failing = !automation.running && automation.lastStatus === "error";
  const next = automation.nextRunAt ? p.triggers.next(when(automation.nextRunAt)) : undefined;
  const meta = automation.running
    ? s.running
    : failing
      ? `${s.error} · ${when(automation.lastRunAt)}`
      : automation.status === "paused"
        ? s.paused
        : (next ?? (automation.lastStatus === "ok" ? p.triggers.last(when(automation.lastRunAt)) : s.none));
  return {
    id: automation.key,
    icon: <Workflow />,
    title: automation.name,
    meta,
    ...(failing ? { error: automation.lastError ?? s.error } : {}),
    details: (
      <Stack gap={4}>
        <Text size="meta" tone="muted">
          {automation.trigger}
        </Text>
        {/* Le prochain passage reste lisible quand la ligne dit l’échec du dernier. */}
        {failing && next ? (
          <Text size="meta" tone="muted">
            {next}
          </Text>
        ) : null}
        {automation.owner && automation.owner !== card.id ? (
          <Text size="meta" tone="muted">
            {p.triggers.owner(nameOf(automation.owner))}
          </Text>
        ) : null}
        {automation.lastRunAt && automation.origin === "space" ? (
          <Text size="meta">
            <Link onPress={() => void resumeWithAgent(automation.id)}>
              {messages().automations.supervision.resumeWith(nameOf(automation.owner ?? card.id))}
            </Link>
          </Text>
        ) : null}
      </Stack>
    ),
  };
}

/** Agent que lance l’étape agent d’une action déterministe (A-21) : Alfred sans `id` ; `null` sans étape agent ou pour une page. */
function stepAgentOf(item: AutomationItem): string | null {
  if (item.action.kind !== "steps") return null;
  const agent = item.action.steps.at(-1)?.agent;
  if (!agent || agent.page) return null;
  return agent.id ?? ALFRED_AGENT;
}

/**
 * Automatisations du panneau : celles dont il est responsable (A-27, le cœur le dit dans `owner`), puis celles qui le
 * lancent (déclencheurs de sa fiche, étape agent qui le vise, A-21 et A-25). Sans `owner` (cœur d’avant A-27) : pour
 * Alfred, les automatisations agentiques qu’aucune fiche ne réclame.
 */
function triggerItemsOf(
  card: RosterAgent,
  agents: readonly RosterAgent[],
  automations: readonly AutomationItem[],
): AutomationItem[] {
  if (card.id === BUILDER_AGENT) return [];
  const claimed = new Set(agents.flatMap((agent) => agent.triggers));
  const launches = (item: AutomationItem) =>
    card.id === ALFRED_AGENT
      ? (item.action.kind === "agent" && !item.action.page && !claimed.has(item.id)) ||
        stepAgentOf(item) === ALFRED_AGENT
      : card.triggers.includes(item.id) || stepAgentOf(item) === card.id;
  return automations.filter((item) => item.owner === card.id || launches(item));
}

const EXCHANGE_STATUS: Record<string, keyof Labels["exchanges"]["statuses"]> = {
  waiting: "waiting",
  ready: "waiting",
  needs_information: "waiting",
  running: "running",
  interrupted: "running",
  success: "done",
  partial: "done",
  accepted: "accepted",
  failed: "failed",
  cancelled: "failed",
  declined: "declined",
  pending: "pending",
  asked: "pending",
};

function exchangeItem(p: Labels, line: ExchangeLine): ProfileItem {
  const kinds = p.exchanges.kinds;
  const title =
    line.kind === "question" || line.kind === "information" || line.kind === "answer"
      ? kinds[line.kind](line.peerName, line.direction === "out")
      : kinds[line.kind](line.peerName);
  const status = line.status ? EXCHANGE_STATUS[line.status] : undefined;
  return {
    id: line.id,
    icon: <ArrowLeftRight />,
    title,
    ...(status ? { meta: p.exchanges.statuses[status] } : {}),
    description: line.text,
  };
}

/** Dossier de travail et modifications de la conversation ouverte. Git n’est lu qu’une fois la vue affichée. */
function Changes({ id }: { id: string }) {
  const conversation = useAgents((state) => state.loaded[id]);
  return conversation ? <ChangesSection conversation={conversation} /> : null;
}

function ChangesSection({ conversation }: { conversation: Conversation }) {
  const t = useT();
  const g = t.agent.git;
  const git = useWorkspaceGit(conversation);
  const byAgent = useSpaceChanges(conversation);
  const changed = git.groups.filter((group) => group.summary?.files.length);
  const unavailable = git.groups.filter((group) => group.error).length;
  const pending = git.loading ? g.reading : unavailable ? g.unavailable(unavailable) : g.none;
  const items: ProfileItem[] = [
    { id: "folder", icon: <Folder />, title: g.workFolder, meta: conversation.cwd },
    ...(changed.length
      ? changed.map(({ path, summary }) => ({
          id: `git-${path}`,
          icon: <FileDiff />,
          title: g.uncommitted,
          description: changesValue(
            summary?.files.length ?? 0,
            summary?.additions != null && summary.deletions != null
              ? { added: summary.additions, removed: summary.deletions }
              : undefined,
          ),
        }))
      : [{ id: "git", icon: <FileDiff />, title: g.uncommitted, meta: pending }]),
    ...(byAgent ? [{ id: "by-agent", icon: <Bot />, title: g.byAgent, description: byAgent }] : []),
  ];
  return (
    <ProfilePanel.Section title={t.agentPanel.changes.title}>
      <ProfilePanel.Items items={items} />
    </ProfilePanel.Section>
  );
}

/** Ce que l’agent peut atteindre, et ce qu’il fait sans demander. */
function Access({ card, sandbox }: { card: RosterAgent; sandbox: string }) {
  const p = useT().agentPanel;
  const a = p.access;
  const folders = useAgentFolders(card.builtIn ? undefined : card.id);
  const features = messages().creation.features.items as Record<string, { label: string }>;
  const capabilities = [...new Set((card.capabilities ?? []).map((id) => features[id]?.label ?? id))];
  const skills = [...new Set(card.skills)];
  const chips = (label: string, names: string[]) =>
    names.length ? { description: <ProfilePanel.Chips label={label} items={names} /> } : { meta: a.none };
  const granted =
    folders.state.status === "loading"
      ? { meta: a.foldersLoading }
      : folders.state.status === "error"
        ? { error: a.foldersFailed(folders.state.error) }
        : folders.draft?.length
          ? chips(a.folders, [
              ...new Set(
                folders.draft.map(
                  (folder) => `${folderLabel(folder.path)} (${folder.writable ? a.readWrite : a.readOnly})`,
                ),
              ),
            ])
          : { meta: a.foldersNone };
  const services: ProfileItem = {
    id: "services",
    icon: <Plug />,
    title: a.services,
    meta: a[OUTSIDE_ACCESS[outsideLevel(card)]],
  };
  const items: ProfileItem[] = card.builtIn
    ? [{ id: "everything", icon: <Shield />, title: sandbox, meta: a.everythingScope }, services]
    : [
        { id: "sandbox", icon: <Shield />, title: sandbox },
        services,
        { id: "skills", icon: <Sparkles />, title: a.skills, ...chips(a.skills, skills) },
        { id: "capabilities", icon: <Wrench />, title: a.capabilities, ...chips(a.capabilities, capabilities) },
        { id: "folders", icon: <Folder />, title: a.folders, ...granted },
      ];
  return (
    <ProfilePanel.Section title={a.title}>
      <ProfilePanel.Items items={items} />
    </ProfilePanel.Section>
  );
}

/** Une section qui vient de `roster.panel` : sa panne, sa lecture, ou son contenu (`undefined` : rien à montrer). */
function coreSection(
  title: string,
  data: AgentPanelData | undefined,
  storeError: string | undefined,
  part: "exchanges" | "notebook" | "activity",
  build: () => ReactNode,
): ReactNode {
  const error = failed(data?.[part] as never) ?? (data ? undefined : storeError);
  if (!error && data) return build();
  return <ProfilePanel.Section title={title}>{error ? <Failure reason={error} /> : <Reading />}</ProfilePanel.Section>;
}

// ---------------------------------------------------------------------------------------------------------------
// Panneau
// ---------------------------------------------------------------------------------------------------------------

export function AgentDetails() {
  const t = useT();
  const p = t.agentPanel;
  const headers = useAgents((state) => state.headers);
  const activeId = useAgents((state) => state.activeId);
  const open = useAgents((state) => state.open);
  const conversation = useAgents((state) => (state.activeId ? state.loaded[state.activeId] : undefined));
  const creator = useShell((state) => isCreator(state));
  const platform = useShell((state) => state.info?.platform ?? "");
  const roster = rosterStore.useStore((state) => state.data);
  useRetain(rosterStore, pillWaitingStore);
  const agents = knownAgents(roster);
  const working = workingAgents(agents, creator);
  // L’agent de la conversation ouverte : son fil ou un échange de son historique ; Alfred sans conversation ouverte.
  const activeHeader = conversation ?? headers.find((header) => header.id === activeId);
  const agentId = activeHeader ? agentOfConversation(activeHeader, working) : ALFRED_AGENT;
  const card = agents.find((agent) => agent.id === agentId) ?? builtInAgents()[0];
  const threadHeader = headers.find(
    (header) => header.thread && !header.archived && (header.agent ?? ALFRED_AGENT) === agentId,
  );
  const threadId = threadHeader?.id;
  // Du fil, seulement ce que le panneau montre : un fragment reçu pendant un tour ne le redessine pas.
  const fill = useAgents((state) => {
    const thread = threadId ? state.loaded[threadId] : undefined;
    return thread?.turns.length ? sessionFill(thread) : undefined;
  });
  const freshPending = useAgents((state) => Boolean(threadId && state.loaded[threadId]?.freshStart));
  const ended = useAgents((state) =>
    threadId ? state.loaded[threadId]?.turns.filter((turn) => turn.endedAt !== undefined).length : undefined,
  );

  // Le fil se charge s’il ne l’est pas (on regarde un ancien échange) : la session vient de lui.
  useEffect(() => {
    if (threadId && !useAgents.getState().loaded[threadId]) void useAgents.getState().ensureLoaded(threadId);
  }, [threadId]);

  const store = agentPanelStore(agentId);
  useRetain(store);
  const data = useStore(store.useStore, (state) => state.data);
  const storeError = useStore(store.useStore, (state) => state.error);
  // Un tour du fil qui finit change l’activité et parfois le carnet : relecture, sans vider le panneau.
  const seenEnded = useRef<number | undefined>(undefined);
  useEffect(() => {
    if (ended === undefined) return;
    const before = seenEnded.current;
    seenEnded.current = ended;
    if (before !== undefined && before !== ended) void store.refresh();
  }, [ended, store]);

  const ownerOf = (id: string) => {
    const header = headers.find((candidate) => candidate.id === id);
    return header ? agentOfConversation(header, working) : undefined;
  };
  // États partagés lus par sélection : seule une ligne de cet agent qui change redessine le panneau.
  const questions = pillWaitingStore.useStore(
    useShallow((state) => (state.data ?? []).filter((id) => ownerOf(id) === agentId)),
  );
  // Activités en cours : lues avec le panneau (pas de lecture de plus au démarrage), puis suivies par leur événement.
  const [liveActivities, setLiveActivities] = useState<PillActivity[] | undefined>(undefined);
  useEffect(
    () =>
      onNativeEvent("pill:activities", (payload) => {
        const view = asView(payload);
        if (view) setLiveActivities(view.activities);
      }),
    [],
  );
  const running = (liveActivities ?? asView(data?.activities)?.activities ?? []).filter((activity) =>
    activity.open?.kind === "conversation" ? ownerOf(activity.open.target) === agentId : activity.source === card.name,
  );
  useRetain(automationsStore);
  const triggerItems = automationsStore.useStore(
    useShallow((state) => triggerItemsOf(card, agents, state.data?.automations ?? [])),
  );
  const automationsError = automationsStore.useStore((state) => (state.data ? undefined : state.error));
  const sessionHours = useAgentPreferences((state) => sessionHoursOf(state.values.sessionHours));
  const [notebookOpen, setNotebookOpen] = useState(false);
  useShowsPlanInPanel(conversation?.id);
  const { section: tasks, modal: taskModal } = useConversationTasks(conversation, listedConversations(headers), open);

  // En cours. Les questions qui attendent, puis ses activités.
  const stop = (id: string) =>
    void stopActivity(id).then(
      (result) => {
        if (!result.stopped)
          notify({ title: p.now.notStopped, description: result.message ?? undefined, tone: "error" });
      },
      (error: unknown) => notify({ title: p.now.notStopped, description: errorMessage(error), tone: "error" }),
    );
  const nowItems: ProfileItem[] = [
    ...questions.map((id, index) => {
      const header = headers.find((candidate) => candidate.id === id);
      return {
        id: `question-${id}-${index}`,
        icon: <MessageCircleQuestion />,
        title: p.now.question,
        meta: p.now.waitingIn(header && !header.thread ? conversationLabel(header) : p.now.inThread),
        isHighlighted: true,
        action: { label: p.now.see, onPress: () => void useAgents.getState().show(id) },
      };
    }),
    ...running.map((activity) => ({
      id: `activity-${activity.id}`,
      icon: <Activity />,
      title: activity.label,
      meta: activity.detail ?? formatDateTimeShort(activity.startedAt),
      ...(activity.stoppable ? { action: { label: p.now.stop, onPress: () => stop(activity.id) } } : {}),
    })),
  ];
  const plan = planSection(conversation?.plan);

  // Automatisations : celles dont il répond, et celles qui le lancent.
  const nameOf = (id: string) => agents.find((agent) => agent.id === id)?.name ?? id;
  const triggers = triggerItems.map((item) => fromSpace(item));
  const builder = card.id === BUILDER_AGENT;

  const exchanges = coreSection(p.exchanges.title, data, storeError, "exchanges", () => {
    const items = value(data?.exchanges)?.items ?? [];
    return items.length ? (
      <ProfilePanel.Section title={p.exchanges.title}>
        <ProfilePanel.Items items={items.map((line) => exchangeItem(p, line))} />
      </ProfilePanel.Section>
    ) : undefined;
  });

  const activityTitle = p.activity.title(value(data?.activity)?.days ?? 7);
  const activity = coreSection(activityTitle, data, storeError, "activity", () => {
    const read = value(data?.activity);
    return read?.turns ? (
      <ProfilePanel.Section title={activityTitle}>
        <ProfilePanel.Stats
          items={[
            { id: "turns", label: p.activity.turns, value: read.turns },
            {
              id: "work",
              label: p.activity.work,
              value: <FormattedValue value={read.workMs} type="duration" durationUnit="ms" />,
            },
            { id: "errors", label: p.activity.errors, value: read.errors },
            // Jetons : seulement si chaque tour porte ceux de son harnais (Claude Code, Codex) ; sinon absents.
            ...(read.tokens !== null
              ? [{ id: "tokens", label: p.activity.tokens, value: compactNumber.format(read.tokens) }]
              : []),
          ]}
        />
      </ProfilePanel.Section>
    ) : undefined;
  });

  const memory = coreSection(p.memory.title, data, storeError, "notebook", () => {
    const notebook = value(data?.notebook);
    if (!notebook?.notes) return undefined;
    const { last } = notebook;
    return (
      <ProfilePanel.Section title={p.memory.title}>
        <ProfilePanel.Items
          items={[
            {
              id: "notebook",
              icon: <BookOpen />,
              title: p.memory.notes(notebook.notes),
              ...(last ? { meta: `${p.memory.lastNote} · ${formatDateTimeShort(last.at)}` } : {}),
              ...(last?.excerpt ? { description: last.excerpt } : {}),
              action: { label: p.memory.open, onPress: () => setNotebookOpen(true) },
            },
          ]}
        />
      </ProfilePanel.Section>
    );
  });

  const changes = conversation ? <Changes id={conversation.id} /> : null;
  const current = [
    nowItems.length ? (
      <ProfilePanel.Section key="now" title={p.now.title}>
        <ProfilePanel.Items items={nowItems} />
      </ProfilePanel.Section>
    ) : null,
    // Le plan et les tâches de fond de la conversation ouverte : ce qui tourne en ce moment.
    ...[plan, tasks].map((section) =>
      section ? (
        <ProfilePanel.Section key={section.id} title={section.title} meta={section.indicator?.label}>
          {section.content}
        </ProfilePanel.Section>
      ) : null,
    ),
    builder && changes ? <Stack key="changes">{changes}</Stack> : null,
    !builder && (automationsError || triggers.length) ? (
      <ProfilePanel.Section key="triggers" title={p.triggers.title}>
        {automationsError ? (
          <Failure reason={automationsError} />
        ) : (
          <ProfilePanel.Items items={triggers.map((automation) => triggerItem(p, automation, card, nameOf))} />
        )}
      </ProfilePanel.Section>
    ) : null,
    exchanges ? <Stack key="exchanges">{exchanges}</Stack> : null,
    activity ? <Stack key="activity">{activity}</Stack> : null,
  ].filter(Boolean);

  const { provider, model, autonomy } = settingsOf(card, threadHeader);
  const sandbox = sandboxOf(card.id, provider, autonomy, platform);
  const sandboxLabel =
    sandbox.state === "active"
      ? p.identity.sandboxActive
      : sandbox.state === "open"
        ? p.identity.sandboxOpen
        : p.identity.sandboxLimited[sandbox.reason];
  const percent = Math.round((fill?.ratio ?? 0) * 100);
  const sessionText = freshPending
    ? p.session.pending
    : percent >= 90
      ? p.session.nearlyFull
      : p.session.fillText(fill?.turns ?? 0, percent);
  const history = historyOf(headers, agentId, working, threadId);

  return (
    <>
      <ProfilePanel
        name={card.name}
        icon={<AgentIcon id={card.id} size={24} />}
        caption={[
          provider ? PROVIDER_LABEL[provider] : p.identity.defaultHarness,
          model || p.identity.defaultModel,
          t.agent.composer.autonomies[autonomy],
        ].join(" · ")}
        {...(card.mission ? { description: card.mission } : {})}
        action={{ label: p.identity.card, onPress: () => openAgentCard(card.id) }}
        {...(threadId && fill
          ? {
              gauge: {
                label: p.session.title,
                value: freshPending ? 0 : percent,
                valueText: sessionText,
                action: {
                  label: p.session.freshStart,
                  ...(freshPending ? { disabledReason: p.session.pending } : {}),
                  onPress: () => {
                    useAgents
                      .getState()
                      .update(threadId, { freshStart: { reason: p.session.freshReason, at: Date.now() } });
                    notify({
                      title: p.session.freshDone,
                      description: p.session.freshDoneDescription,
                      tone: "success",
                    });
                  },
                },
              },
            }
          : {})}
        views={[
          {
            id: "current",
            label: p.views.current,
            content: current.length ? current : <Text tone="muted">{p.now.nothing}</Text>,
          },
          {
            id: "profile",
            label: p.views.profile,
            content: (
              <>
                {/* Une instance par agent : les dossiers de l’un ne s’affichent jamais chez l’autre. */}
                <Access key={card.id} card={card} sandbox={sandboxLabel} />
                {memory}
              </>
            ),
          },
          {
            id: "history",
            label: t.agent.thread.history,
            content: (
              <>
                {fill ? (
                  <ProfilePanel.Section title={p.session.title}>
                    <ProfilePanel.Items
                      items={[
                        {
                          id: "session",
                          icon: <Clock />,
                          title: fill.startedAt
                            ? `${p.session.since} ${formatDateTimeShort(fill.startedAt)}`
                            : p.session.title,
                          meta: p.session.rule(sessionHours, MAX_SESSION_TURNS),
                        },
                      ]}
                    />
                  </ProfilePanel.Section>
                ) : null}
                {history.length ? (
                  <ProfilePanel.Section title={p.history.title}>
                    <HistoryTree history={history} known={headers} activeId={activeId} onOpen={open} />
                  </ProfilePanel.Section>
                ) : null}
                {builder ? null : changes}
              </>
            ),
          },
        ]}
      />
      {taskModal}
      {notebookOpen ? (
        <Suspense fallback={null}>
          <NotebookModal agent={card.id} name={card.name} onClose={() => setNotebookOpen(false)} />
        </Suspense>
      ) : null}
    </>
  );
}

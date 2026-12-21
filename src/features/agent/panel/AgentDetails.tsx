/**
 * Panneau de droite d’un agent (AP-17, docs/agents-et-pastille.md), sur `ProfilePanel` de socle-ui (D-706) : un condensé.
 * Qui il est, sa mission, ses travaux en cours, ses automatisations ; puis le reste, une ligne par sujet, à déplier.
 *
 * L’état se dit en mots, sans point ni pastille ; une panne se dit à sa place, jamais une absence, même sujet replié.
 * Chemin de chargement : `agentPanelData.ts`. Le panneau n’est monté qu’ouvert (AppShell), et un sujet replié n’est pas
 * monté : Git n’est lu qu’une fois les modifications dépliées.
 */
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import {
  Button,
  FormattedValue,
  Link,
  type ProfileItem,
  type ProfileMoreItem,
  ProfilePanel,
  type ProfileScheduleItem,
  Stack,
  Text,
} from "socle-ui";
import { useStore } from "zustand";
import { useShallow } from "zustand/react/shallow";
import { messages, useT } from "../../../i18n";
import { localDateTime, localNumber, localRelativeTime } from "../../../i18n/format";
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
import {
  changesValue,
  HistoryTree,
  useConversationTasks,
  useSpaceChanges,
  useToday,
  useWorkspaceGit,
} from "../ConversationList";
import { conversationLabel } from "../conversationTree";
import { PROVIDER_LABEL } from "../harness/types";
import { formatDateTimeShort } from "../lib/delivery";
import type { Conversation, ConversationHeader } from "../model";
import { listedConversations } from "../pageOrigin";
import { useShowsPlanInPanel } from "../planPanel";
import { useAgents } from "../store";
import { conversationState } from "../summary";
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

const clock = localDateTime({ hour: "2-digit", minute: "2-digit" });
const weekday = localDateTime({ weekday: "short", day: "numeric", month: "short" });
const relativeDay = localRelativeTime({ numeric: "auto" });

/** « aujourd’hui », « demain », sinon « lun. 23 déc. » ; `today` : le jour courant, en `toDateString`. */
function dayOf(at: number, today: string): string {
  const days = Math.round((new Date(new Date(at).toDateString()).getTime() - new Date(today).getTime()) / 86_400_000);
  return days === 0 || days === 1 ? relativeDay.format(days, "day") : weekday.format(at);
}

/** Automatisations montrées d’emblée, avec toutes celles en échec ; les autres derrière « Tout voir ». */
const SHOWN_TRIGGERS = 5;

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
 * Une automatisation du panneau : son heure, son jour ou son état en mots, son échec ; au dépli, son déclencheur, son
 * dernier passage, son responsable quand c’est un autre agent (elle lance celui-ci, A-25) et « Reprendre avec <agent> »
 * après un passage (A-31).
 */
function triggerItem(
  p: Labels,
  automation: Automation,
  card: RosterAgent,
  nameOf: (id: string) => string,
  today: string,
): ProfileScheduleItem {
  const s = p.triggers.statuses;
  const paused = automation.status === "paused";
  const next = automation.nextRunAt && !paused ? Date.parse(automation.nextRunAt) : undefined;
  const last = automation.lastRunAt ? formatDateTimeShort(Date.parse(automation.lastRunAt)) : undefined;
  const failing = !automation.running && automation.lastStatus === "error";
  const error = failing ? `${s.error} : ${automation.lastError ?? last ?? ""}` : (automation.problem ?? undefined);
  const lines = [
    automation.trigger,
    ...(last ? [p.triggers.last(last)] : []),
    ...(automation.owner && automation.owner !== card.id ? [p.triggers.owner(nameOf(automation.owner))] : []),
  ];
  return {
    id: automation.key,
    ...(next ? { time: clock.format(next) } : {}),
    title: automation.name,
    meta: automation.running ? s.running : paused ? s.paused : next ? dayOf(next, today) : automation.trigger,
    ...(error ? { error } : {}),
    details: (
      <Stack gap={4}>
        {lines.map((line) => (
          <Text key={line} size="meta" tone="muted">
            {line}
          </Text>
        ))}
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

/** Une mission encore ouverte compte parmi les travaux en cours. */
const isOpenMission = (line: ExchangeLine) =>
  Boolean(line.status) && ["waiting", "running", "pending"].includes(EXCHANGE_STATUS[line.status ?? ""] ?? "");

function exchangeItem(p: Labels, line: ExchangeLine): ProfileItem {
  const kinds = p.exchanges.kinds;
  const kind =
    line.kind === "question" || line.kind === "information" || line.kind === "answer"
      ? kinds[line.kind](line.peerName, line.direction === "out")
      : kinds[line.kind](line.peerName);
  const status = line.status ? EXCHANGE_STATUS[line.status] : undefined;
  return {
    id: line.id,
    title: line.text,
    meta: status ? `${kind} · ${p.exchanges.statuses[status]}` : kind,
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
    { id: "folder", title: g.workFolder, meta: conversation.cwd },
    ...(changed.length
      ? changed.map(({ path, summary }) => ({
          id: `git-${path}`,
          title: g.uncommitted,
          description: changesValue(
            summary?.files.length ?? 0,
            summary?.additions != null && summary.deletions != null
              ? { added: summary.additions, removed: summary.deletions }
              : undefined,
          ),
        }))
      : [{ id: "git", title: g.uncommitted, meta: pending }]),
    ...(byAgent ? [{ id: "by-agent", title: g.byAgent, description: byAgent }] : []),
  ];
  return <ProfilePanel.Items items={items} />;
}

/** Ce que l’agent peut atteindre, et ce qu’il fait sans demander. */
function Access({ card, sandbox, settings }: { card: RosterAgent; sandbox: string; settings: string }) {
  const p = useT().agentPanel;
  const a = p.access;
  const folders = useAgentFolders(card.builtIn ? undefined : card.id);
  const features = messages().creation.features.items as Record<string, { label: string }>;
  const capabilities = [...new Set((card.capabilities ?? []).map((id) => features[id]?.label ?? id))];
  const skills = [...new Set(card.skills)];
  const listed = (names: string[]) => ({ meta: names.length ? names.join(", ") : a.none });
  const granted =
    folders.state.status === "loading"
      ? { meta: a.foldersLoading }
      : folders.state.status === "error"
        ? { error: a.foldersFailed(folders.state.error) }
        : folders.draft?.length
          ? listed([
              ...new Set(
                folders.draft.map(
                  (folder) => `${folderLabel(folder.path)} (${folder.writable ? a.readWrite : a.readOnly})`,
                ),
              ),
            ])
          : { meta: a.foldersNone };
  const model: ProfileItem = { id: "model", title: p.identity.model, meta: settings };
  const services: ProfileItem = {
    id: "services",
    title: a.services,
    meta: a[OUTSIDE_ACCESS[outsideLevel(card)]],
  };
  const items: ProfileItem[] = card.builtIn
    ? [{ id: "everything", title: sandbox, meta: a.everythingScope }, model, services]
    : [
        { id: "sandbox", title: sandbox },
        model,
        services,
        { id: "skills", title: a.skills, ...listed(skills) },
        { id: "capabilities", title: a.capabilities, ...listed(capabilities) },
        { id: "folders", title: a.folders, ...granted },
      ];
  return <ProfilePanel.Items items={items} />;
}

/** Un sujet qui vient de `roster.panel` : sa panne (dite aussi replié), sa lecture, ou son contenu ; absent s’il est vide. */
function coreTopic(
  topic: Pick<ProfileMoreItem, "id" | "label">,
  p: Labels,
  data: AgentPanelData | undefined,
  storeError: string | undefined,
  part: "exchanges" | "notebook" | "activity",
  build: () => Pick<ProfileMoreItem, "meta" | "content"> | undefined,
): ProfileMoreItem[] {
  const error = failed(data?.[part] as never) ?? (data ? undefined : storeError);
  if (error) return [{ ...topic, meta: p.notRead, isError: true, content: <Failure reason={error} /> }];
  if (!data) return [{ ...topic, meta: messages().common.loading, content: <Reading /> }];
  const built = build();
  return built ? [{ ...topic, ...built }] : [];
}

/** Conversations au repos montrées d’emblée, au plus. Celles qui travaillent ou attendent y sont toutes. */
const SHOWN_CONVERSATIONS = 5;

/**
 * Conversations de l’agent dès l’ouverture du panneau (AP-40) : celles qui travaillent, attendent, ont échoué ou ne sont
 * pas lues, puis les plus récentes ; « Tout voir » montre les autres.
 */
function Conversations({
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
  const [all, setAll] = useState(false);
  const isIdle = (header: ConversationHeader) => conversationState(header, runtime[header.id]) === "idle";
  const active = history.filter((header) => !isIdle(header));
  const idle = history.filter(isIdle);
  const shown = [...active, ...(all ? idle : idle.slice(0, SHOWN_CONVERSATIONS))];
  return (
    <ProfilePanel.Section title={t.agentPanel.conversations.title}>
      <HistoryTree history={shown} known={known} activeId={activeId} onOpen={onOpen} />
      {shown.length < history.length ? (
        <Text>
          <Link onPress={() => setAll(true)}>{t.common.seeAll(String(history.length))}</Link>
        </Text>
      ) : null}
    </ProfilePanel.Section>
  );
}

/** Session du fil : depuis quand, sa règle, et « Repartir à neuf ». */
function Session({
  since,
  text,
  rule,
  isPending,
  onRenew,
}: {
  since: string | undefined;
  text: string;
  rule: string;
  isPending: boolean;
  onRenew: () => void;
}) {
  const p = useT().agentPanel;
  return (
    <Stack gap={8} align="start">
      <Stack gap={4}>
        <Text>{text}</Text>
        <Text size="meta" tone="muted">
          {since ? `${p.session.since} ${since}. ${rule}` : rule}
        </Text>
      </Stack>
      <Button size="sm" onPress={onRenew} {...(isPending ? { disabledReason: p.session.pending } : {})}>
        {p.session.freshStart}
      </Button>
    </Stack>
  );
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
  const today = useToday();
  const threadState = useAgents((state) =>
    threadHeader ? conversationState(threadHeader, state.runtime[threadHeader.id]) : "idle",
  );
  // La demande à laquelle il répond, quand aucune activité ne la dit déjà.
  const request = useAgents((state) => {
    const turn = threadId ? state.loaded[threadId]?.turns.at(-1) : undefined;
    return turn?.status === "running" ? turn.user.text : undefined;
  });
  const plan = planSection(conversation?.plan);
  const steps = conversation?.plan ?? [];
  const doneSteps = steps.filter((step) => step.status === "completed").length;
  const step =
    steps.find((candidate) => candidate.status === "inProgress") ?? steps.find((s) => s.status === "pending");
  const missions = value(data?.exchanges)?.items ?? [];
  const missionsError = failed(data?.exchanges) ?? (data ? undefined : storeError);

  // Travaux en cours : ce qui attend l’utilisateur, ses activités, son plan, ses missions ouvertes.
  const works: ProfileItem[] = [
    ...questions.map((id, index) => {
      const header = headers.find((candidate) => candidate.id === id);
      return {
        id: `question-${id}-${index}`,
        title: p.now.question,
        meta: p.now.waitingIn(header && !header.thread ? conversationLabel(header) : p.now.inThread),
        isPending: true,
        action: { label: p.now.see, onPress: () => void useAgents.getState().show(id) },
      };
    }),
    ...running.map((activity) => ({
      id: `activity-${activity.id}`,
      title: activity.label,
      meta: activity.detail ?? p.now.since(clock.format(activity.startedAt)),
      ...(activity.stoppable ? { action: { label: p.now.stop, onPress: () => stop(activity.id) } } : {}),
    })),
    ...(threadState === "working" && !running.length
      ? [{ id: "answer", title: p.now.answering, ...(request ? { meta: request.slice(0, 120) } : {}) }]
      : []),
    ...(plan && step
      ? [
          {
            id: "plan",
            title: step.text,
            meta: p.now.step(steps.indexOf(step) + 1, steps.length),
            progress: (doneSteps / steps.length) * 100,
            details: plan.content,
          },
        ]
      : []),
    ...missions.filter(isOpenMission).map((line) => exchangeItem(p, line)),
  ];
  const tasksRunning = Boolean(tasks?.indicator);

  // Automatisations : celles dont il répond, et celles qui le lancent ; le prochain passage d’abord.
  const nameOf = (id: string) => agents.find((agent) => agent.id === id)?.name ?? id;
  const nextOf = (automation: Automation) =>
    automation.nextRunAt && automation.status !== "paused"
      ? Date.parse(automation.nextRunAt)
      : Number.POSITIVE_INFINITY;
  const triggers = triggerItems
    .map((item) => fromSpace(item))
    .sort((left, right) => (nextOf(left) === nextOf(right) ? 0 : nextOf(left) - nextOf(right)));
  const automationsRead = automationsStore.useStore((state) => Boolean(state.data));
  const [allTriggers, setAllTriggers] = useState(false);
  const shownTriggers = allTriggers
    ? triggers
    : triggers.filter(
        (automation, index) => index < SHOWN_TRIGGERS || automation.lastStatus === "error" || automation.problem,
      );
  const builder = card.id === BUILDER_AGENT;

  const { provider, model, autonomy } = settingsOf(card, threadHeader);
  const harness = provider ? PROVIDER_LABEL[provider] : p.identity.defaultHarness;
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

  // Le reste : une ligne par sujet, son résumé à droite.
  const more: ProfileMoreItem[] = [
    ...(plan && !step ? [{ id: "plan", label: plan.title, meta: plan.indicator?.label, content: plan.content }] : []),
    ...(tasks && !tasksRunning ? [{ id: "tasks", label: tasks.title, content: tasks.content }] : []),
    ...(conversation && builder
      ? [
          {
            id: "changes-builder",
            label: p.changes.title,
            isDefaultOpen: true,
            content: <Changes id={conversation.id} />,
          },
        ]
      : []),
    ...coreTopic({ id: "exchanges", label: p.exchanges.title }, p, data, storeError, "exchanges", () => {
      const past = missions.filter((line) => !isOpenMission(line));
      const failures = past.filter((line) => line.status && EXCHANGE_STATUS[line.status] === "failed").length;
      return past.length
        ? {
            meta: failures ? p.exchanges.failedCount(failures) : String(past.length),
            content: <ProfilePanel.Items items={past.map((line) => exchangeItem(p, line))} />,
          }
        : undefined;
    }),
    ...coreTopic({ id: "memory", label: p.memory.title }, p, data, storeError, "notebook", () => {
      const notebook = value(data?.notebook);
      if (!notebook?.notes) return undefined;
      const { last } = notebook;
      return {
        meta: p.memory.notes(notebook.notes),
        content: (
          <Stack gap={8} align="start">
            {last ? (
              <Stack gap={4}>
                {last.excerpt ? <Text>{last.excerpt}</Text> : null}
                <Text size="meta" tone="muted">
                  {`${p.memory.lastNote} · ${formatDateTimeShort(last.at)}`}
                </Text>
              </Stack>
            ) : null}
            <Button size="sm" onPress={() => setNotebookOpen(true)}>
              {p.memory.open}
            </Button>
          </Stack>
        ),
      };
    }),
    ...coreTopic(
      { id: "activity", label: p.activity.title(value(data?.activity)?.days ?? 7) },
      p,
      data,
      storeError,
      "activity",
      () => {
        const read = value(data?.activity);
        return read?.turns
          ? {
              meta: p.activity.turnsCount(read.turns),
              content: (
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
              ),
            }
          : undefined;
      },
    ),
    ...(threadId && fill
      ? [
          {
            id: "session",
            label: p.session.title,
            meta: freshPending ? p.session.renewed : p.session.percent(percent),
            content: (
              <Session
                since={fill.startedAt ? formatDateTimeShort(fill.startedAt) : undefined}
                text={sessionText}
                rule={p.session.rule(sessionHours, MAX_SESSION_TURNS)}
                isPending={freshPending}
                onRenew={() => {
                  useAgents
                    .getState()
                    .update(threadId, { freshStart: { reason: p.session.freshReason, at: Date.now() } });
                  notify({
                    title: p.session.freshDone,
                    description: p.session.freshDoneDescription,
                    tone: "success",
                  });
                }}
              />
            ),
          },
        ]
      : []),
    {
      id: "access",
      label: p.access.title,
      meta: t.agent.composer.autonomies[autonomy],
      // Une instance par agent : les dossiers de l’un ne s’affichent jamais chez l’autre.
      content: (
        <Access
          key={card.id}
          card={card}
          sandbox={sandboxLabel}
          settings={[harness, model || p.identity.defaultModel].join(" · ")}
        />
      ),
    },
    ...(conversation && !builder
      ? [{ id: "changes", label: p.changes.title, content: <Changes id={conversation.id} /> }]
      : []),
  ];

  return (
    <>
      <ProfilePanel
        name={card.name}
        icon={<AgentIcon id={card.id} size={24} />}
        status={
          questions.length || threadState === "attention"
            ? p.states.waiting
            : running.length || tasksRunning || threadState === "working"
              ? p.states.working
              : p.states.idle
        }
        caption={model ? `${harness} · ${model}` : harness}
        {...(card.mission ? { description: card.mission } : {})}
        action={{ label: p.identity.card, onPress: () => openAgentCard(card.id) }}
        {...(threadId && fill
          ? { gauge: { label: p.session.title, value: freshPending ? 0 : percent, valueText: sessionText } }
          : {})}
      >
        <ProfilePanel.Section title={p.now.title}>
          {works.length ? <ProfilePanel.Items items={works} /> : null}
          {tasksRunning ? tasks?.content : null}
          {missionsError ? <Failure reason={missionsError} /> : null}
          {!works.length && !tasksRunning && !missionsError ? (
            data ? (
              <Text tone="muted">{p.now.nothing}</Text>
            ) : (
              <Reading />
            )
          ) : null}
        </ProfilePanel.Section>
        {history.length ? (
          // Une instance par agent : « Tout voir » chez l’un ne vaut pas chez l’autre.
          <Conversations key={card.id} history={history} known={headers} activeId={activeId} onOpen={open} />
        ) : null}
        {builder ? null : (
          <ProfilePanel.Section title={p.triggers.title}>
            {automationsError ? (
              <Failure reason={automationsError} />
            ) : triggers.length ? (
              <ProfilePanel.Schedule
                items={shownTriggers.map((automation) => triggerItem(p, automation, card, nameOf, today))}
              />
            ) : automationsRead ? (
              <Text tone="muted">{p.triggers.empty}</Text>
            ) : (
              <Reading />
            )}
            {shownTriggers.length < triggers.length ? (
              <Text>
                <Link onPress={() => setAllTriggers(true)}>{t.common.seeAll(String(triggers.length))}</Link>
              </Text>
            ) : null}
          </ProfilePanel.Section>
        )}
        <ProfilePanel.More label={p.more(card.name)} items={more} />
      </ProfilePanel>
      {taskModal}
      {notebookOpen ? (
        <Suspense fallback={null}>
          <NotebookModal agent={card.id} name={card.name} onClose={() => setNotebookOpen(false)} />
        </Suspense>
      ) : null}
    </>
  );
}

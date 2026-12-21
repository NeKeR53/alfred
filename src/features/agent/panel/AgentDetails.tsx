/**
 * Panneau de droite d’un agent (AP-17, docs/agents-et-pastille.md) : qui il est, ce qu’il fait maintenant, ce qui le
 * lance, ses missions et échanges, ses accès, sa mémoire, sa session, son activité, son historique ; puis, repliés
 * (sauf pour Builder), les modifications de la conversation ouverte et son dossier de travail.
 *
 * Chaque section se replie (choix gardé par `Drawer`) ; une section vide n’est pas montrée ; une section en panne le
 * dit, jamais une absence. Chemin de chargement : `agentPanelData.ts`. Le panneau n’est monté qu’ouvert (AppShell).
 */
import { Bot, ConciergeBell, Hammer } from "lucide-react";
import { lazy, type ReactNode, Suspense, useEffect, useRef, useState } from "react";
import {
  Badge,
  type DetailField,
  type DetailSection,
  Drawer,
  Link,
  ProgressBar,
  Stack,
  type StatusTone,
  Text,
} from "socle-ui";
import { useStore } from "zustand";
import { useShallow } from "zustand/react/shallow";
import { messages, useT } from "../../../i18n";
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
import { ChangedFiles, HistoryTree, useConversationTasks, useWorkspaceGit } from "../ConversationList";
import { conversationLabel } from "../conversationTree";
import { PROVIDER_LABEL } from "../harness/types";
import { formatDateTimeShort } from "../lib/delivery";
import type { ConversationHeader } from "../model";
import { listedConversations } from "../pageOrigin";
import { useShowsPlanInPanel } from "../planPanel";
import { useAgents } from "../store";
import { historyOf, MAX_SESSION_BYTES, MAX_SESSION_TURNS, sessionHoursOf } from "../thread";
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

const AGENT_ICON: Record<string, ReactNode> = {
  [ALFRED_AGENT]: <ConciergeBell size={20} aria-hidden="true" />,
  [BUILDER_AGENT]: <Hammer size={20} aria-hidden="true" />,
};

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

/** Une ligne d’état en pastille (`Badge`), seule couleur permise dans une valeur. */
function statusField(id: string, label: string, text: string, tone: StatusTone, details?: ReactNode): DetailField {
  return {
    id,
    label,
    value: id,
    type: "status",
    statuses: { [id]: { label: text, tone } },
    ...(details ? { details } : {}),
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------------------------------------------

/** Identité : icône, nom, « harnais · modèle · autonomie », mission, bac à sable et règle d’action. */
function Identity({
  card,
  thread,
  platform,
}: {
  card: RosterAgent;
  thread: ConversationHeader | undefined;
  platform: string;
}) {
  const t = useT();
  const p = t.agentPanel;
  const provider = thread?.provider ?? card.provider ?? undefined;
  const model = thread?.model ?? card.model ?? undefined;
  const autonomy = thread?.autonomy ?? (card.withoutAsking.includes("espace") ? "workspace" : "ask");
  const sandbox = sandboxOf(card.id, provider, autonomy, platform);
  const sandboxLabel =
    sandbox.state === "active"
      ? p.identity.sandboxActive
      : sandbox.state === "open"
        ? p.identity.sandboxOpen
        : p.identity.sandboxLimited[sandbox.reason];
  const sandboxTone: StatusTone =
    sandbox.state === "active" ? "success" : sandbox.state === "open" ? "info" : "warning";
  const line = [
    provider ? PROVIDER_LABEL[provider] : p.identity.defaultHarness,
    model || p.identity.defaultModel,
    t.agent.composer.autonomies[autonomy],
  ].join(" · ");
  return (
    <Stack gap={8}>
      <Stack direction="row" gap={8}>
        {AGENT_ICON[card.id] ?? <Bot size={20} aria-hidden="true" />}
        <Text weight="strong">{card.name}</Text>
      </Stack>
      <Text size="meta" tone="muted">
        {line}
      </Text>
      {card.mission ? <Text tone="muted">{card.mission}</Text> : null}
      <Stack direction="row" gap={8} wrap aria-label={p.identity.tags}>
        <Badge tone={sandboxTone}>{sandboxLabel}</Badge>
        <Badge tone="neutral">{p.identity[OUTSIDE_BADGE[outsideLevel(card)]]}</Badge>
      </Stack>
    </Stack>
  );
}

const OUTSIDE_BADGE = { free: "autonomous", drafts: "draftsFreely", asks: "asksFirst" } as const;
const OUTSIDE_ACCESS = { free: "servicesFree", drafts: "servicesDrafts", asks: "servicesAsk" } as const;

const TRIGGER_TONE: Record<string, StatusTone> = { error: "danger", running: "running", paused: "neutral" };

/**
 * Une automatisation du panneau : son état, son déclencheur, son dernier échec ; son responsable quand c’est un
 * autre agent (elle lance celui-ci, A-25) ; et « Reprendre avec <agent> » après un passage (A-31). Le lien vit dans la
 * ligne, une seule action par ligne (spec Drawer).
 */
function triggerField(
  p: Labels,
  automation: Automation,
  card: RosterAgent,
  nameOf: (id: string) => string,
): DetailField {
  const when = (at: string | null) => (at ? formatDateTimeShort(Date.parse(at)) : "");
  const s = p.triggers.statuses;
  const state = automation.running
    ? "running"
    : automation.lastStatus === "error"
      ? "error"
      : automation.status === "paused"
        ? "paused"
        : automation.lastStatus === "ok"
          ? "ok"
          : "none";
  const text =
    state === "error"
      ? `${s.error} · ${when(automation.lastRunAt)}`
      : state === "running" || state === "paused"
        ? s[state]
        : automation.nextRunAt
          ? p.triggers.next(when(automation.nextRunAt))
          : state === "ok"
            ? p.triggers.last(when(automation.lastRunAt))
            : s.none;
  const tone = TRIGGER_TONE[state] ?? (state === "ok" ? "success" : "neutral");
  return statusField(
    `trigger-${automation.key}`,
    automation.name,
    text,
    tone,
    <Stack gap={4}>
      <Text size="meta" tone="muted">
        {automation.trigger}
      </Text>
      {/* Le prochain passage reste lisible quand la pastille dit l’échec du dernier. */}
      {state === "error" && automation.nextRunAt ? (
        <Text size="meta" tone="muted">
          {p.triggers.next(when(automation.nextRunAt))}
        </Text>
      ) : null}
      {automation.lastError ? (
        <Text size="meta" tone="danger">
          {automation.lastError}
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
    </Stack>,
  );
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

/** Modifications de la conversation ouverte : Git n’est lu que section dépliée (le repli ne monte pas son contenu). */
function ChangesContent({ id }: { id: string }) {
  const conversation = useAgents((state) => state.loaded[id]);
  const git = useWorkspaceGit(conversation);
  return conversation ? <ChangedFiles conversation={conversation} git={git} /> : null;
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
const EXCHANGE_TONE: Record<string, StatusTone> = {
  waiting: "pending",
  running: "running",
  done: "success",
  failed: "danger",
  declined: "neutral",
  accepted: "success",
  pending: "warning",
};

function exchangeField(p: Labels, line: ExchangeLine): DetailField {
  const kinds = p.exchanges.kinds;
  const out = line.direction === "out";
  const label =
    line.kind === "question" || line.kind === "information" || line.kind === "answer"
      ? kinds[line.kind](line.peerName, out)
      : kinds[line.kind](line.peerName);
  const status = line.status ? EXCHANGE_STATUS[line.status] : undefined;
  if (!status) return { id: line.id, label, value: line.text };
  // Une mission : son état en pastille, son texte au dépli.
  return statusField(line.id, label, p.exchanges.statuses[status], EXCHANGE_TONE[status] ?? "neutral", line.text);
}

function accessSection(p: Labels, card: RosterAgent, folders: ReturnType<typeof useAgentFolders>): DetailSection {
  const a = p.access;
  // Alfred et Builder ont tout : aucune clôture, aucune liste, une seule ligne.
  if (card.builtIn)
    return {
      id: "agent-access",
      title: a.title,
      fields: [{ id: "everything", label: a.everythingScope, value: a.everything }],
    };
  const services: DetailField = {
    id: "services",
    label: a.services,
    value: a[OUTSIDE_ACCESS[outsideLevel(card)]],
  };
  const features = messages().creation.features.items as Record<string, { label: string }>;
  const capabilities = (card.capabilities ?? []).map((id) => features[id]?.label ?? id);
  const folderValue =
    folders.state.status === "loading"
      ? a.foldersLoading
      : folders.state.status === "error"
        ? a.foldersFailed(folders.state.error)
        : folders.draft?.length
          ? folders.draft.map((folder) => `${folderLabel(folder.path)} (${folder.writable ? a.readWrite : a.readOnly})`)
          : a.foldersNone;
  return {
    id: "agent-access",
    title: a.title,
    fields: [
      card.skills.length
        ? { id: "skills", label: a.skills, value: card.skills, type: "tags" }
        : { id: "skills", label: a.skills, value: a.none },
      capabilities.length
        ? { id: "capabilities", label: a.capabilities, value: capabilities, type: "tags" }
        : { id: "capabilities", label: a.capabilities, value: a.none },
      Array.isArray(folderValue)
        ? { id: "folders", label: a.folders, value: folderValue, type: "tags" }
        : { id: "folders", label: a.folders, value: folderValue },
      services,
    ],
  };
}

/** Une section qui vient de `roster.panel` : sa panne, sa lecture, ou ses champs (absente si `fields` est vide). */
function coreSection(
  base: Omit<DetailSection, "fields" | "content">,
  data: AgentPanelData | undefined,
  storeError: string | undefined,
  part: "exchanges" | "notebook" | "activity",
  build: () => Pick<DetailSection, "fields" | "content" | "indicator" | "actions"> | undefined,
): DetailSection | undefined {
  const error = failed(data?.[part] as never) ?? (data ? undefined : storeError);
  if (error) return { ...base, content: <Failure reason={error} /> };
  if (!data) return { ...base, content: <Reading /> };
  const built = build();
  return built ? { ...base, ...built } : undefined;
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
  const folders = useAgentFolders(card.builtIn ? undefined : card.id);
  const sessionHours = useAgentPreferences((state) => sessionHoursOf(state.values.sessionHours));
  const [notebookOpen, setNotebookOpen] = useState(false);
  useShowsPlanInPanel(conversation?.id);
  const { section: tasks, modal: taskModal } = useConversationTasks(conversation, listedConversations(headers), open);

  // 2. Maintenant : les questions qui attendent, ses activités en cours.
  const stop = (id: string) =>
    void stopActivity(id).then(
      (result) => {
        if (!result.stopped)
          notify({ title: p.now.notStopped, description: result.message ?? undefined, tone: "error" });
      },
      (error: unknown) => notify({ title: p.now.notStopped, description: errorMessage(error), tone: "error" }),
    );
  const nowFields: DetailField[] = [
    ...questions.map((id, index) => {
      const header = headers.find((candidate) => candidate.id === id);
      const where = header?.thread ? p.now.inThread : header ? conversationLabel(header) : p.now.inThread;
      return {
        id: `question-${id}-${index}`,
        label: p.now.question,
        value: p.now.waitingIn(where),
        action: { type: "link" as const, label: p.now.see, onPress: () => void useAgents.getState().show(id) },
      };
    }),
    ...running.map((activity) => ({
      id: `activity-${activity.id}`,
      label: activity.label,
      value: activity.detail ?? formatDateTimeShort(activity.startedAt),
      ...(activity.stoppable
        ? { action: { type: "link" as const, label: p.now.stop, onPress: () => stop(activity.id) } }
        : {}),
    })),
  ];
  const nowSection: DetailSection | undefined = nowFields.length
    ? {
        id: "agent-now",
        title: p.now.title,
        fields: nowFields,
        // L’état de la section : un point à gauche du titre (D-698), jamais une pastille à droite.
        ...(questions.length
          ? {
              indicator: {
                tone: "warning" as const,
                label: p.now.questionsWaiting(questions.length),
                count: questions.length,
              },
            }
          : running.length
            ? { indicator: { tone: "running" as const, label: p.now.activitiesRunning(running.length) } }
            : {}),
      }
    : undefined;
  // Le plan et les tâches de fond de la conversation ouverte suivent « Maintenant » : ce qui tourne en ce moment.
  const plan = planSection(conversation?.plan);

  // 3. Automatisations : celles dont il répond, et celles qui le lancent.
  const nameOf = (id: string) => agents.find((agent) => agent.id === id)?.name ?? id;
  const triggers = triggerItems.map((item) => fromSpace(item));
  const failedTriggers = triggers.filter((automation) => automation.lastStatus === "error").length;
  const runningTriggers = triggers.filter((automation) => automation.running).length;
  const triggersSection: DetailSection | undefined =
    card.id === BUILDER_AGENT
      ? undefined
      : automationsError
        ? { id: "agent-triggers", title: p.triggers.title, content: <Failure reason={automationsError} /> }
        : triggers.length
          ? {
              id: "agent-triggers",
              title: p.triggers.title,
              ...(failedTriggers
                ? { indicator: { tone: "danger" as const, label: p.triggers.failedCount(failedTriggers) } }
                : runningTriggers
                  ? { indicator: { tone: "running" as const, label: p.triggers.runningCount(runningTriggers) } }
                  : {}),
              fields: triggers.map((automation) => triggerField(p, automation, card, nameOf)),
            }
          : undefined;

  // 4. Missions et échanges.
  const exchangesSection = coreSection(
    { id: "agent-exchanges", title: p.exchanges.title },
    data,
    storeError,
    "exchanges",
    () => {
      const items = value(data?.exchanges)?.items ?? [];
      if (!items.length) return undefined;
      const count = (status: string) =>
        items.filter((line) => line.status && EXCHANGE_STATUS[line.status] === status).length;
      const [toDecide, failedCount, runningCount] = [count("pending"), count("failed"), count("running")];
      const indicator = toDecide
        ? { tone: "warning" as const, label: p.exchanges.toDecide(toDecide), count: toDecide }
        : failedCount
          ? { tone: "danger" as const, label: p.exchanges.failedCount(failedCount) }
          : runningCount
            ? { tone: "running" as const, label: p.exchanges.runningCount(runningCount) }
            : undefined;
      return { fields: items.map((line) => exchangeField(p, line)), ...(indicator ? { indicator } : {}) };
    },
  );

  // 6. Mémoire.
  const memorySection = coreSection({ id: "agent-memory", title: p.memory.title }, data, storeError, "notebook", () => {
    const notebook = value(data?.notebook);
    if (!notebook?.notes) return undefined;
    return {
      actions: [{ id: "open-notebook", label: p.memory.open, primary: true, onPress: () => setNotebookOpen(true) }],
      fields: [
        { id: "notes", label: p.memory.notebook, value: p.memory.notes(notebook.notes) },
        ...(notebook.last
          ? [{ id: "written", label: p.memory.written, value: notebook.last.at, type: "relative" as const }]
          : []),
        ...(notebook.last?.excerpt
          ? [{ id: "last-note", label: p.memory.lastNote, value: notebook.last.excerpt }]
          : []),
      ],
    };
  });

  // 7. Session du fil.
  const sessionSection: DetailSection | undefined =
    threadId && fill
      ? {
          id: "agent-session",
          title: p.session.title,
          ...(freshPending
            ? { indicator: { tone: "info" as const, label: p.session.pending } }
            : fill.ratio >= 0.9
              ? { indicator: { tone: "warning" as const, label: p.session.nearlyFull } }
              : {}),
          actions: [
            {
              id: "fresh",
              label: p.session.freshStart,
              primary: true,
              ...(freshPending ? { disabledReason: p.session.pending } : {}),
              onPress: () => {
                useAgents
                  .getState()
                  .update(threadId, { freshStart: { reason: p.session.freshReason, at: Date.now() } });
                notify({ title: p.session.freshDone, description: p.session.freshDoneDescription, tone: "success" });
              },
            },
          ],
          fields: [
            ...(fill.startedAt
              ? [{ id: "since", label: p.session.since, value: fill.startedAt, type: "relative" as const }]
              : []),
            { id: "turns", label: p.session.turns, value: fill.turns, type: "number" },
          ],
          content: (
            <Stack gap={8}>
              {freshPending ? (
                <Text tone="muted">{p.session.pending}</Text>
              ) : (
                <ProgressBar
                  label={p.session.fill}
                  value={Math.round(fill.ratio * 100)}
                  tone={fill.ratio >= 0.9 ? "warning" : "accent"}
                  valueText={p.session.fillText(
                    fill.turns,
                    MAX_SESSION_TURNS,
                    Math.round(fill.bytes / 1000),
                    MAX_SESSION_BYTES / 1000,
                  )}
                />
              )}
              <Text size="meta" tone="muted">
                {p.session.rule(sessionHours, MAX_SESSION_TURNS)}
              </Text>
            </Stack>
          ),
        }
      : undefined;

  // 8. Activité sur 7 jours.
  const activitySection = coreSection(
    { id: "agent-activity", title: p.activity.title(value(data?.activity)?.days ?? 7) },
    data,
    storeError,
    "activity",
    () => {
      const activity = value(data?.activity);
      if (!activity?.turns) return undefined;
      return {
        ...(activity.errors
          ? { indicator: { tone: "warning" as const, label: p.activity.errorsCount(activity.errors) } }
          : {}),
        fields: [
          { id: "work", label: p.activity.work, value: activity.workMs, type: "duration", durationUnit: "ms" },
          { id: "turns", label: p.activity.turns, value: activity.turns, type: "number" },
          { id: "errors", label: p.activity.errors, value: activity.errors, type: "number" },
          // Jetons : seulement si chaque tour porte ceux de son harnais (Claude Code, Codex) ; sinon la ligne est absente.
          ...(activity.tokens !== null
            ? [{ id: "tokens", label: p.activity.tokens, value: activity.tokens, type: "number" as const }]
            : []),
        ],
      };
    },
  );

  // 9. Historique, puis le repli des modifications de la conversation ouverte (ouvert pour Builder).
  const history = historyOf(headers, agentId, working, threadId);
  const historySection: DetailSection | undefined = history.length
    ? {
        id: "agent-history",
        title: t.agent.thread.history,
        content: <HistoryTree history={history} known={headers} activeId={activeId} onOpen={open} />,
      }
    : undefined;
  const builder = agentId === BUILDER_AGENT;
  const changesSection: DetailSection | undefined = conversation
    ? {
        id: builder ? "agent-changes-builder" : "agent-changes",
        title: p.changes.title,
        defaultCollapsed: !builder,
        content: <ChangesContent id={conversation.id} />,
      }
    : undefined;

  const identity: DetailSection = {
    id: "agent-identity",
    title: p.identity.title,
    actions: [{ id: "card", label: p.identity.card, primary: true, onPress: () => openAgentCard(card.id) }],
    content: <Identity card={card} thread={threadHeader} platform={platform} />,
  };
  const sections = [
    identity,
    nowSection,
    plan,
    tasks,
    triggersSection,
    exchangesSection,
    accessSection(p, card, folders),
    memorySection,
    sessionSection,
    activitySection,
    historySection,
    changesSection,
  ].filter((section): section is DetailSection => Boolean(section));

  return (
    <>
      {/* Chaque titre garde la colonne du point : rien ne bouge quand un état apparaît ou disparaît (D-698). */}
      <Drawer sections={sections} sectionIndicators />
      {taskModal}
      {notebookOpen ? (
        <Suspense fallback={null}>
          <NotebookModal agent={card.id} name={card.name} onClose={() => setNotebookOpen(false)} />
        </Suspense>
      ) : null}
    </>
  );
}

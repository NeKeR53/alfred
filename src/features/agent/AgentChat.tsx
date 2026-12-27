/**
 * Une conversation en pleine page : barre d’outils, relevé, question de l’agent et saisie (`ChatPage` de socle-ui).
 * Partagée par la page Agent et par les pages agent des modules.
 */

import { Square } from "lucide-react";
import { lazy, type ReactNode, Suspense, useRef, useState } from "react";
import {
  type Action,
  Alert,
  ChatPage,
  ChatTranscript,
  InlineEdit,
  Skeleton,
  SkeletonGroup,
  Stack as SocleStack,
} from "socle-ui";
import { useShallow } from "zustand/react/shallow";
import { useT } from "../../i18n";
import { Row, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useAlfredRouting } from "../roster/routing";
import { ALFRED_AGENT } from "../roster/store";
import { useThreadTraces } from "../roster/traces";
import { useConversationLabel } from "./agentLabel";
import { backgroundWorkOf } from "./backgroundWork";
import { Composer, ComposerNotices, ConversationOptions } from "./Composer";
import { PROVIDER_LABEL } from "./harness";
import { type Conversation, type ConversationHeader, type ConversationRuntime, MAX_TITLE_LENGTH } from "./model";
import { closeWork, openWork, useShownWork, workContext, workDraftKey } from "./openedWork";
import { modelChoiceLabel, useHarnessCatalog } from "./panel/agentPreferences";
import { livePlan } from "./panel/PlanSteps";
import { useRunningPassages } from "./passages";
import { ConversationQueue } from "./QueueList";
import { useStopRunning } from "./stopRunning";
import { useAgents } from "./store";
import { ConversationQuestion, Transcript } from "./Transcript";
import { agentQuestion } from "./transcript/agentQuestions";
import { useWorkAgent, WorkClock, WorkTitle } from "./WorkHeader";

const WorkView = lazy(() => import("./WorkView"));

const NO_WORK: ConversationHeader[] = [];
const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };

export function AgentChat({
  conversation,
  title,
  actions = [],
  header = true,
  loading,
  loadError,
  onRetryLoad,
  alerts,
  empty,
  placeholder,
  renaming = false,
  onRenamingChange = () => undefined,
  toolbarEnd,
  shown = true,
  embedded = "page",
  quiet = false,
  aside,
  asideLabel,
}: {
  conversation?: Conversation;
  /** Titre affiché sans conversation. */
  title?: string;
  actions?: Action[];
  /** Faux : le titre et les actions sont déjà dans la barre du haut ; la page n’a pas de barre d’outils. */
  header?: boolean;
  loading: boolean;
  loadError: boolean;
  onRetryLoad: () => void;
  /** Encarts propres à la page, au-dessus de la saisie. */
  alerts?: ReactNode;
  /** Relevé d’une conversation vide. */
  empty: ReactNode;
  /** Invite de la saisie d’une conversation vide. */
  placeholder?: string;
  renaming?: boolean;
  onRenamingChange?: (renaming: boolean) => void;
  toolbarEnd?: ReactNode;
  /** Faux : page gardée montée, masquée ; la saisie rend le focus et les fichiers déposés à la page affichée. */
  shown?: boolean;
  /**
   * `container` : dans une colonne, un panneau ou une modale, le relevé et la saisie se posent dans le conteneur
   * (spec de ChatPage) ; `page` : le gabarit ChatPage. Les composants sont les mêmes.
   */
  embedded?: "page" | "container";
  /** Placée par une page : la saisie reste discrète, même en pleine page. */
  quiet?: boolean;
  /** Colonne à droite de la conversation (suivi des conversations, fenêtre détachée). */
  aside?: ReactNode;
  asideLabel?: string;
}) {
  const t = useT();
  const label = useConversationLabel(conversation);
  const surface = useRef<HTMLDivElement>(null);
  const withinSurface = () => surface.current;
  const spacePath = useShell((state) => state.snapshot?.path);
  const runtime = useAgents((state) => (conversation ? state.runtime[conversation.id] : undefined)) ?? idle;
  const rename = useAgents((state) => state.rename);
  const saveError = useAgents((state) => state.saveError);
  const retrySave = useAgents((state) => state.retrySave);
  const [dragging, setDragging] = useState(false);
  // Le fil d’Alfred montre, entre ses tours, les échanges entre agents (AP-16) ; ils ne le réveillent pas.
  const alfredThread = Boolean(conversation?.thread) && (conversation?.agent ?? ALFRED_AGENT) === ALFRED_AGENT;
  // Et les questions posées à l’utilisateur, comme des messages (AP-159) ; un autre fil montre les siennes.
  const traces = useThreadTraces(conversation?.id, alfredThread);
  // Ce que l’aiguilleur a fait des demandes de la pastille (AP-91) ; le fil ne l’attend pas.
  const routing = useAlfredRouting(alfredThread);
  // Ses passages d’automatisation et ses sous-agents se lisent dans son fil, à leur heure (AP-48).
  const threadAgent = conversation?.thread ? (conversation.agent ?? ALFRED_AGENT) : undefined;
  const work = useAgents(useShallow((state) => (threadAgent ? backgroundWorkOf(state.headers, threadAgent) : NO_WORK)));
  const passages = useRunningPassages(threadAgent, work, runtime.status === "idle" ? undefined : conversation?.id);
  // Travail d’un sous-agent ouvert à la place du fil (AP-142).
  const task = useShownWork(conversation?.id, shown);
  const stopTask = useAgents((state) => state.stopTask);
  const workAgent = useWorkAgent(conversation);
  const stopRunning = useStopRunning(conversation, work, passages);
  // Le modèle ne s’affiche qu’au-dessus des messages : sans message ni modèle à nommer, la liste ne se lit pas.
  const { models } = useHarnessCatalog(
    conversation?.provider ?? "claude",
    conversation?.cwd || spacePath || "",
    Boolean(conversation?.turns.length && (conversation.model || conversation.launched)),
  );
  // Le nom de la conversation : borné par ChatPage (`title`) pour laisser la place au reste de la barre.
  const titleEdit = (
    <SocleStack as="span" data-test="agent-title">
      <InlineEdit
        key={conversation?.id}
        label={t.agent.conversationName}
        value={label ?? title ?? t.agent.agent}
        // Un fil porte le nom de son agent : il ne se renomme pas.
        isDisabled={!conversation?.started || conversation.thread === true || Boolean(conversation.archive)}
        isEditing={renaming}
        onEditingChange={onRenamingChange}
        maxLength={MAX_TITLE_LENGTH}
        // Vide, l’ancien nom est gardé.
        onSave={(next) => {
          if (conversation && next.trim() && next.trim() !== conversation.title) void rename(conversation.id, next);
        }}
      />
    </SocleStack>
  );
  const toolbar = (
    <Row gap="sm">
      {/* Comme la portée de l’agent dans OneApp : le harnais en contexte du titre ; l’origine va au-dessus du relevé. */}
      {conversation ? (
        <Text as="span" tone="muted" size="meta">
          {PROVIDER_LABEL[conversation.provider]}
        </Text>
      ) : null}
      {toolbarEnd}
    </Row>
  );
  const notices =
    saveError || alerts || (conversation && shown) ? (
      <>
        {saveError ? (
          <Alert
            tone="danger"
            action={{
              label: t.agent.chat.retrySave,
              onPress: () => void retrySave(),
            }}
          >
            {saveError}
          </Alert>
        ) : null}
        {alerts}
        {conversation && shown ? <ComposerNotices conversationId={conversation.id} /> : null}
      </>
    ) : undefined;
  // Posés sur la saisie, dans cet ordre (D-742) : le plan de la réponse en cours, les messages en attente, la question
  // de l’agent.
  const retry = useAgents((state) => state.retry);
  const onResume = () => {
    if (conversation)
      void retry(conversation.id).catch((error) =>
        notify({ title: t.agent.transcript.notSent, description: errorMessage(error), tone: "error" }),
      );
  };
  const plan = conversation && shown ? livePlan(conversation, runtime, onResume) : undefined;
  // Montée seulement quand l’agent demande quelque chose.
  const question =
    conversation && shown && (runtime.approvals.length || agentQuestion(conversation, runtime)) ? (
      <ConversationQuestion conversation={conversation} runtime={runtime} />
    ) : undefined;
  // Une archive du fil (AP-122) se lit ; la suite s’écrit dans le fil.
  const writable = shown && !conversation?.archive;
  const composer =
    conversation && writable ? (
      <Composer
        conversation={conversation}
        work={
          task
            ? {
                draftKey: workDraftKey(conversation.id, task.taskId),
                placeholder: t.agent.tasks.writeAbout(workAgent.name),
                context: () => workContext(task),
                onSent: closeWork,
                onRefused: () => openWork(conversation.id, task.taskId),
              }
            : undefined
        }
        responding={runtime.status !== "idle"}
        stopRunning={stopRunning}
        placeholder={placeholder}
        onDraggingChange={setDragging}
        // Dans une page, la saisie ne prend ni le focus à l’affichage, ni les fichiers déposés ailleurs.
        quiet={embedded === "container" || quiet}
        dropWithin={embedded === "container" || quiet ? withinSurface : undefined}
      />
    ) : undefined;
  const responding = runtime.status !== "idle";
  // Montée seulement quand un message attend.
  const waiting = runtime.queued.some((item) => !item.sending);
  const queue = conversation && shown && waiting ? <ConversationQueue conversationId={conversation.id} /> : undefined;
  const options =
    conversation && writable ? <ConversationOptions conversation={conversation} responding={responding} /> : undefined;
  // Chargement, échec et conversation vide : l’emplacement vide du relevé de Socle.
  const transcript =
    task && conversation ? (
      <Suspense fallback={<ChatTranscript empty={<Skeleton />} />}>
        <WorkView key={task.taskId} conversation={conversation} task={task} />
      </Suspense>
    ) : loading && !loadError ? (
      <ChatTranscript
        empty={
          <SkeletonGroup label={t.agent.chat.loading}>
            <SocleStack gap={8}>
              <Skeleton width="60%" />
              <Skeleton />
              <Skeleton width="80%" />
              <Skeleton width="40%" />
            </SocleStack>
          </SkeletonGroup>
        }
      />
    ) : loadError ? (
      <ChatTranscript
        empty={
          <Alert tone="danger" action={{ label: t.common.retry, onPress: onRetryLoad }}>
            {t.agent.chat.loadFailed}
          </Alert>
        }
      />
    ) : conversation && (conversation.turns.length || traces.length || work.length || passages.length) ? (
      <Transcript
        conversation={conversation}
        runtime={runtime}
        traces={traces}
        routing={routing}
        work={work}
        passages={passages}
        context={{
          modelLabel: modelChoiceLabel(
            { provider: conversation.provider, model: conversation.model, effort: conversation.effort },
            models,
            conversation.launched,
          ),
        }}
      />
    ) : (
      <ChatTranscript label={label === undefined ? undefined : t.agent.conversationOf(label)} empty={empty} />
    );
  const container = embedded === "container";
  const bar = header || container;
  const stopWork: Action[] =
    conversation && task?.stoppable && task.status === "running"
      ? [
          {
            id: "stop-work",
            label: t.agent.tasks.stop,
            icon: <Square size={13} fill="currentColor" />,
            onPress: () =>
              void stopTask(conversation.id, task.taskId).catch((error: unknown) =>
                notify({ title: t.agent.list.taskNotStopped, description: errorMessage(error), tone: "error" }),
              ),
          },
        ]
      : [];
  return (
    <ChatPage
      rootRef={surface}
      layout={container ? "container" : "page"}
      actionsLabel={t.agent.theConversation}
      // Fenêtre principale : le nom et les actions sont dans la barre du haut ; dans un cadre, la barre est toujours là.
      // Un travail ouvert a son en-tête, avec ou sans barre du haut.
      actions={task ? stopWork : bar ? actions : undefined}
      title={task && conversation ? <WorkTitle conversation={conversation} task={task} /> : bar ? titleEdit : undefined}
      toolbar={task ? <WorkClock task={task} /> : bar ? toolbar : undefined}
      // Le dépôt de fichiers arrive par le système (Tauri) : la saisie le signale, la page montre le cadre.
      isDraggingFiles={dragging}
      alerts={notices}
      {...(plan ? { plan } : {})}
      queue={queue}
      question={question}
      composer={composer}
      options={options}
      {...(aside ? { aside } : {})}
      {...(asideLabel ? { asideLabel } : {})}
    >
      {transcript}
    </ChatPage>
  );
}

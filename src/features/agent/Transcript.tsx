import { memo, type ReactNode, useEffect } from "react";
import {
  AgentMessage,
  AgentReport,
  Alert,
  AttachmentChip,
  AttachmentList,
  BackgroundTasks,
  ChatMessage,
  ChatTranscript,
  ErrorBoundary,
  ImageViewerScope,
  isLongPaste,
  MentionText,
  MessageActions,
  Text as SocleText,
  Stack,
  WorkStatus,
  WorkSummary,
} from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { RoutingLine } from "../roster/RoutingLine";
import { placeRouting, type Routing } from "../roster/routing";
import { knownAgents, rosterStore } from "../roster/store";
import { TraceLine } from "../roster/TraceLine";
import { type AgentTrace, placeTraces } from "../roster/traces";
import { useHeard } from "../voice/heard";
import { Activities, type Activity, activityItems, hasActivityOutput, isRunning } from "./Activities";
import { conversationLabel, useConversationLabel } from "./agentLabel";
import { isAutomationRun, OPEN_REPORTS, splitContract, workAgent, workOutcome } from "./backgroundWork";
import { isPasteTitle, restoreMessageDraft } from "./Composer";
import { followViewLink, openFileTab } from "./conversationViews";
import { followLink } from "./files";
import type { ApprovalRequest } from "./harness";
import { loadConversationImage, referencedLocalImages } from "./lib/chatImages";
import { mentionReferences } from "./lib/composerReferences";
import { referencedLocalFiles } from "./lib/conversationFileKinds";
import { type Delivery, deliveryLabel, formatDateTimeShort } from "./lib/delivery";
import { meetingCards } from "./lib/meetingCards";
import { pageCaptures } from "./lib/pageCaptures";
import { type TurnVerification, turnVerification } from "./lib/verification";
import {
  type AgentQuestion,
  type Conversation,
  type ConversationHeader,
  type ConversationRuntime,
  isNotice,
  type QueuedMessage,
  splitSubject,
  type Turn,
  type TurnItem,
  type UserMessage,
} from "./model";
import { PlacementCard } from "./PlacementCard";
import type { RunningPassage } from "./passages";
import { stopPassage, stopWork } from "./stopWork";
import { useAgents } from "./store";
import { AgentMarkdown } from "./transcript/AgentMarkdown";
import { AgentQuestionCard } from "./transcript/AgentQuestionCard";
import { agentQuestion, withoutAgentQuestion } from "./transcript/agentQuestions";
import { ChatAttachments } from "./transcript/ChatAttachments";
import { ConversationFiles } from "./transcript/ConversationFiles";
import { ConversationImages } from "./transcript/ConversationImages";
import { conversationFileActions } from "./transcript/fileActions";
import { MeetingCards } from "./transcript/MeetingCards";
import { PageCaptures } from "./transcript/PageCaptures";
import { type ConversationResources, ConversationResourcesContext } from "./transcript/resources";
import { SaidMarkdown } from "./transcript/SaidMarkdown";
import { producedFiles, producedImages, uniqueFiles } from "./transcript/turnFiles";
import { sendUserMessage, sendUserWords } from "./userWords";

/*
 * Relevé d’une conversation, repris de `ChatTranscript` de OneApp : le message de l’utilisateur en bulle à droite,
 * puis le travail de l’agent replié derrière son résumé (« A travaillé pendant 12 s · 3 outils appelés ») et sa
 * réponse finale en clair, les images et fichiers du tour. Aucune différence Git, ni ici, ni sous la saisie, ni
 * dans le panneau (demande d’Alexandre, 2026-12-22). La question de l’agent ou l’autorisation attendue se pose dans une
 * carte au-dessus de la saisie.
 */

/** Événement qui demande à la saisie d’une conversation d’ajouter une citation (« Citer dans la réponse »). */
export const QUOTE_EVENT = "alfred:agent-quote";

/** Un message de l’utilisateur long (2 000 caractères ou 20 lignes) s’affiche en pièce « Message », comme un collage. */
export const isLongChatText = isLongPaste;

/** Actions du store ajoutées par le moteur des conversations ; le relevé ne montre leurs boutons que si elles existent. */
type TurnActions = {
  resend?: (conversationId: string, turnId: string) => Promise<unknown>;
  /** `"user"` : historique jusqu’avant ce tour ; `"reply"` : jusqu’à ce tour compris. */
  fork?: (conversationId: string, turnId: string, from?: "user" | "reply") => Promise<unknown>;
  /** Compteur des envois de l’utilisateur par conversation : le relevé se recolle en bas à chaque envoi. */
  follow?: Record<string, number>;
};

type Block = { key: string; message?: string; occurredAt?: number; activities?: Activity[] };

/** Suite des éléments d’un tour : messages et séries d’activités consécutives. */
function blocksOf(items: readonly TurnItem[]): Block[] {
  const result: Block[] = [];
  for (const item of items) {
    if (item.kind === "message") {
      const message = splitSubject(item.content).text;
      if (message.trim()) result.push({ key: item.id, message, occurredAt: item.occurredAt });
      continue;
    }
    // Une réflexion terminée sans contenu n’apporte rien au relevé.
    if (item.activityKind === "analysis" && item.status === "completed" && !hasActivityOutput(item)) continue;
    const last = result.at(-1);
    if (last?.activities) last.activities.push(item);
    else result.push({ key: item.id, activities: [item] });
  }
  return result;
}

/** Outils appelés pendant un tour, sans la réflexion (« 0 outils appelés » compris), comme `workSummary` de OneApp. */
export function turnToolCount(turn: Turn): number {
  return turn.items.filter((item) => item.kind === "activity" && item.activityKind !== "analysis").length;
}

/**
 * Réponse finale d’un tour terminé, comme `work` de OneApp : le dernier message non vide, même suivi d’activités. Elle
 * reste visible sous le résumé ; le reste du tour se replie derrière lui.
 */
export function finalMessage(turn: Turn): Extract<TurnItem, { kind: "message" }> | undefined {
  if (turn.status !== "done") return undefined;
  for (let index = turn.items.length - 1; index >= 0; index -= 1) {
    const item = turn.items[index];
    if (item.kind === "message" && splitSubject(item.content).text.trim()) return item;
  }
  return undefined;
}

/** Le texte affiché de la réponse finale d’un tour. */
const replyText = (turn: Turn) => {
  const final = finalMessage(turn);
  return final && splitSubject(final.content).text;
};

/**
 * Remise du message de l’utilisateur, d’après les accusés du harnais (`Turn.delivery`) : en cours d’envoi, reçu, puis
 * envoyé dès que le modèle le traite. Un tour arrêté avant toute réponse est « interrompu ».
 */
export function turnDelivery(turn: Turn): Delivery {
  const status: Delivery["status"] = turn.undelivered
    ? "failed"
    : turn.status === "running" && turn.delivery
      ? turn.delivery
      : turn.status === "cancelled" && turn.items.every(isNotice)
        ? "cancelled"
        : "sent";
  return { startedAt: turn.startedAt, status };
}

/** Ligne de contexte de OneApp en tête du relevé : « Depuis {origine} · {date} » (une reprise vient de son origine). */
function contextLine(conversation: Conversation): string {
  const forkedFrom = (conversation as Conversation & { forkedFrom?: { title: string } }).forkedFrom;
  const origin = conversation.origin?.title ?? forkedFrom?.title;
  return `${origin ? messages().agent.transcript.from(origin) : ""}${formatDateTimeShort(conversation.createdAt)}`;
}

/** Horodatage court d’un message, au bout de sa rangée d’actions. */
function Time({ value }: { value: number }) {
  return <time dateTime={new Date(value).toISOString()}>{formatDateTimeShort(value)}</time>;
}

const NO_FILES: readonly string[] = [];

/** Un message court garde ses vignettes à droite de son texte ; un tableau ou du code prend toute la largeur. */
const fitsBeside = (text: string, files: number) =>
  files > 0 && files <= 2 && text.length <= 600 && !/^\s*(?:```|~~~|\|)/m.test(text);

const AssistantEntry = memo(function AssistantEntry({
  content,
  cwd,
  timestamp,
  files = NO_FILES,
  onQuote,
  onFork,
  conversationId,
  heard,
}: {
  content: string;
  /** La phrase de cette réponse que le journal de la voix garde (AP-153). */
  heard?: string | undefined;
  /** La conversation : la phrase dite de la réponse s’y voit et s’y réécoute (AP-145). */
  conversationId?: string;
  cwd: string;
  timestamp?: number;
  /** Fichiers remis pendant le tour : avec ceux que le message cite. */
  files?: readonly string[];
  onQuote: (text: string) => void;
  onFork?: () => void;
}) {
  const t = useT();
  const reply = splitSubject(content);
  const shown = withoutAgentQuestion(splitContract(reply.text).text);
  const citedImages = referencedLocalImages(shown);
  const shownFiles = uniqueFiles([...referencedLocalFiles(shown), ...files]);
  const text = conversationId ? (
    <SaidMarkdown text={shown} cwd={cwd} conversation={conversationId} say={reply.say} heard={heard} />
  ) : (
    <AgentMarkdown text={shown} cwd={cwd} />
  );
  const beside = fitsBeside(shown, shownFiles.length);
  const thumbnails = (
    <ConversationFiles
      files={shownFiles}
      label={t.agent.transcript.turnFiles}
      {...(beside ? { direction: "column" as const } : {})}
    />
  );
  return (
    <ChatMessage
      role="assistant"
      author="Alfred"
      actions={<MessageActions content={shown} onQuote={onQuote} onFork={onFork} />}
      meta={
        timestamp !== undefined && Number.isFinite(new Date(timestamp).getTime()) ? <Time value={timestamp} /> : null
      }
    >
      {beside ? (
        <Stack direction="row" gap={16} align="start">
          <Stack fill>{text}</Stack>
          {thumbnails}
        </Stack>
      ) : (
        text
      )}
      {citedImages.length || (shownFiles.length && !beside) ? (
        <Stack gap={16} padding={{ top: 12 }}>
          <ConversationImages images={citedImages} label={t.agent.transcript.citedImages} />
          {beside ? null : thumbnails}
        </Stack>
      ) : null}
    </ChatMessage>
  );
});

/**
 * Messages et activités d’un tour, mémorisés sur l’identité de leurs blocs : pendant un flux, seul le bloc qui change
 * est réconcilié.
 */
const Entries = memo(function Entries({
  blocks,
  cwd,
  liveSince,
  timestamp,
  files,
  onQuote,
  onFork,
  onOpenFile,
  conversationId,
  heard,
}: {
  blocks: Block[];
  conversationId?: string;
  /** La phrase dite de la réponse finale, sans marque (AP-153). */
  heard?: string | undefined;
  cwd: string;
  /** Fichiers remis pendant le tour, montrés avec sa réponse. */
  files?: readonly string[];
  /** L’agent travaille depuis ce moment : la dernière série d’outils porte les neuf carrés et le temps. */
  liveSince?: number;
  /** Heure de la réponse, montrée sur le dernier message du tour. */
  timestamp?: number;
  onQuote: (text: string) => void;
  onFork?: () => void;
  onOpenFile: (path: string) => void;
}) {
  return blocks.map((block, index) =>
    block.message !== undefined ? (
      <AssistantEntry
        key={block.key}
        content={block.message}
        cwd={cwd}
        // Comme OneApp : chaque message de l’agent porte son heure ; un message plus ancien, sans heure, prend celle du tour.
        timestamp={block.occurredAt ?? (index === blocks.length - 1 ? timestamp : undefined)}
        files={files}
        onQuote={onQuote}
        onFork={onFork}
        {...(conversationId ? { conversationId } : {})}
        heard={heard}
      />
    ) : (
      <Activities
        key={block.key}
        activities={block.activities ?? []}
        live={liveSince !== undefined}
        {...(liveSince !== undefined && index === blocks.length - 1 ? { startedAt: liveSince } : {})}
        onOpenFile={onOpenFile}
      />
    ),
  );
});

/** État du travail en cours, repris de `currentWorkActivity` de OneApp. */
export function runningLabel(turn: Turn, runtime: ConversationRuntime): string {
  const t = messages().agent.transcript;
  if (runtime.approvals.length) return t.approvalRequired;
  // La session déjà ouverte sert : le tour se prépare, rien ne se connecte.
  if (runtime.status === "connecting" && runtime.launching) return t.connecting;
  const latest = turn.items.at(-1);
  if (latest?.kind === "message") return t.writing;
  if (latest?.kind === "activity" && !["completed", "failed", "cancelled", "stopped"].includes(latest.status))
    return latest.activityKind === "analysis" ? t.thinking : t.toolRunning(latest.title || t.toolFallback);
  return t.working;
}

/**
 * Libellé du travail en cours, avec le nombre d’appels d’outils du tour : l’utilisateur voit l’effort de l’agent
 * pendant qu’il travaille, pas seulement dans le résumé.
 */
export function workingLabel(turn: Turn, runtime: ConversationRuntime): string {
  const label = runningLabel(turn, runtime);
  const count = turnToolCount(turn);
  return count ? messages().agent.transcript.withToolCalls(label, count) : label;
}

/**
 * L’agent travaille, et aucune ligne d’outils ne le montre déjà : les neuf carrés et le temps (D-740). Réfléchir et
 * écrire se lisent dans leur mouvement ; seuls un accord attendu et une connexion prennent un mot.
 */
function TurnStatus({ turn, runtime }: { turn: Turn; runtime: ConversationRuntime }) {
  const t = useT();
  const { startedAt } = turn;
  if (runtime.approvals.length) return <WorkStatus phase="approval" startedAt={startedAt} />;
  if (runtime.status === "connecting" && runtime.launching)
    return <WorkStatus label={t.agent.transcript.connecting} startedAt={startedAt} />;
  return <WorkStatus phase={turn.items.at(-1)?.kind === "message" ? "writing" : "thinking"} startedAt={startedAt} />;
}

/** Travail d’un tour fini : une ligne, qui s’ouvre sur ses outils et les messages écrits entre eux (D-741). */
function TurnWork({
  turn,
  blocks,
  ...entry
}: {
  turn: Turn;
  blocks: Block[];
  cwd: string;
  onQuote: (text: string) => void;
  onFork?: () => void;
  onOpenFile: (path: string) => void;
}) {
  if (!blocks.length) return null;
  const durationMs = (turn.endedAt ?? turn.startedAt) - turn.startedAt;
  // Des outils seuls : leur ligne suffit, un clic ouvre la liste.
  if (blocks.length === 1 && blocks[0].activities)
    return <Activities activities={blocks[0].activities} durationMs={durationMs} onOpenFile={entry.onOpenFile} />;
  const items = blocks.flatMap((block) => (block.activities ?? []).flatMap((activity) => activityItems(activity)));
  return (
    <WorkSummary durationMs={durationMs} items={items}>
      <Entries blocks={blocks} {...entry} />
    </WorkSummary>
  );
}

/** Repère d’un message de l’utilisateur dans la marge du fil (D-747) ; une relance et une mission n’en sont pas. */
function marksOf(turns: readonly Turn[]): { key: string; label: string }[] {
  return turns.flatMap(({ id, user, retryOf }) => {
    if (retryOf || user.mission) return [];
    const label = user.text.trim() || user.attachments[0]?.name || user.contexts.find(({ hidden }) => !hidden)?.title;
    return label ? [{ key: id, label: label.slice(0, 200) }] : [];
  });
}

/** La conversation en a fini : l’agent ne répond plus, aucun tour ne tourne, aucun message n’attend dans la file. */
function conversationSettled(conversation: Conversation, runtime: ConversationRuntime): boolean {
  return runtime.status === "idle" && !runtime.queued.length && conversation.turns.at(-1)?.status !== "running";
}

/**
 * Bulle d’un message de l’utilisateur (`ChatMessage`). `delivery` : son état d’envoi, toujours visible tant qu’il n’est
 * pas remis (D-442 de Socle) ; `sending` : en pointillés tant que l’agent ne l’a pas lu (D-443).
 */
function UserBubble({
  message,
  cwd,
  delivery,
  meta,
  actions,
}: {
  message: UserMessage;
  cwd: string;
  delivery?: "sending" | "failed";
  meta: ReactNode;
  actions: ReactNode;
}) {
  const t = useT();
  const { attachments, text, references } = message;
  // Un contexte caché (pour l’agent seul) ne s’affiche pas dans le relevé. Un texte collé par l’utilisateur reste
  // visible ; ce qu’Alfred a joint tient dans le petit « i » de la bulle (AP-154).
  const contexts = message.contexts.filter((context) => !context.hidden);
  const pastes = contexts.filter((context) => isPasteTitle(context.title));
  const added = contexts.filter((context) => !isPasteTitle(context.title)).map(({ title, text }) => ({ title, text }));
  const mentions = mentionReferences(references ?? []);
  const pieces =
    attachments.length || pastes.length ? (
      <>
        {attachments.length ? <ChatAttachments attachments={attachments} /> : null}
        {pastes.length ? (
          <AttachmentList>
            {pastes.map((paste) => (
              <AttachmentChip key={paste.id} kind="text" name={paste.title} text={paste.text} />
            ))}
          </AttachmentList>
        ) : null}
      </>
    ) : null;
  const body = !text ? null : mentions.length ? (
    <MentionText text={text} references={mentions} />
  ) : isLongChatText(text) ? (
    <AttachmentChip kind="text" name={t.agent.transcript.messageChip} text={text} />
  ) : (
    <AgentMarkdown text={text} cwd={cwd} />
  );
  return (
    <ChatMessage
      role="user"
      // Sans texte, pas de bulle : les pièces jointes forment le message et passent seules des pointillés au plein
      // (D-615 de Socle).
      attachments={pieces}
      context={added}
      actions={actions}
      meta={meta}
      {...(delivery ? { delivery } : {})}
    >
      {body}
    </ChatMessage>
  );
}

const UserEntry = memo(function UserEntry({
  turn,
  cwd,
  onResend,
  onFork,
}: {
  turn: Turn;
  cwd: string;
  onResend?: () => void;
  onFork?: () => void;
}) {
  const t = useT();
  const { mission } = turn.user;
  const delivery = turnDelivery(turn);
  // Pas encore pris par le modèle (envoi, ou reçu par le harnais qui le donnera à la prochaine étape) ou non envoyé :
  // l’état reste visible sous la bulle.
  const shown =
    delivery.status === "sending" || delivery.status === "received"
      ? "sending"
      : delivery.status === "failed"
        ? "failed"
        : undefined;
  // Une mission n’est pas un message de l’utilisateur : la ligne dit qui la confie, et mène à son fil (AP-46).
  if (mission)
    return (
      <AgentMessage
        from={mission.from}
        to={mission.to}
        nature="task"
        text={turn.user.text}
        time={formatDateTimeShort(turn.startedAt)}
        dateTime={new Date(turn.startedAt).toISOString()}
        defaultExpanded
        onOpenFrom={() => void useAgents.getState().show(mission.coordinator)}
      />
    );
  return (
    <UserBubble
      message={turn.user}
      cwd={cwd}
      delivery={shown}
      actions={<MessageActions content={turn.user.text} onRetry={onResend} onFork={onFork} />}
      meta={
        delivery.status === "received" ? (
          // Reçu par l’agent, pas encore lu : il le prendra à la prochaine étape (bulle en pointillés, D-443 de Socle).
          t.agent.transcript.receivedNextStep
        ) : (
          <>
            {deliveryLabel(delivery.status)} · <Time value={delivery.startedAt} />
          </>
        )
      }
    />
  );
});

/**
 * Message de la file en train de partir (« Envoyer maintenant », ou le suivant au bout d’un tour) : il a quitté la pile
 * au-dessus de la saisie et entre dans le relevé, en pointillés, jusqu’à ce qu’il devienne un tour (D-443 de Socle).
 * Les messages qui attendent restent dans la pile, pas dans le relevé.
 */
function LeavingEntry({ cwd, item }: { cwd: string; item: QueuedMessage }) {
  const t = useT();
  return (
    <UserBubble message={item.message} cwd={cwd} delivery="sending" actions={null} meta={t.agent.delivery.sending} />
  );
}

/**
 * Tour de la conversation. Mémorisé sur ses propriétés : pendant qu’un agent écrit, les tours terminés gardent le même
 * objet et ne sont pas redessinés ; seul le tour en cours l’est.
 */
const TurnView = memo(function TurnView({
  conversationId,
  cwd,
  turn,
  last,
  working,
  routing,
  heard,
  onQuote,
  onOpenFile,
  onRetry,
  resend,
  fork,
}: {
  conversationId: string;
  cwd: string;
  turn: Turn;
  last: boolean;
  /** État de la conversation, pour le dernier tour pendant une réponse. */
  working?: ConversationRuntime;
  /** Ce que l’aiguilleur a fait de cette demande de la pastille (AP-91). */
  routing?: Routing;
  /** La phrase de sa réponse qu’Alfred a fait entendre (AP-153). */
  heard?: string | undefined;
  onQuote: (text: string) => void;
  onOpenFile: (path: string) => void;
  onRetry: () => void;
  resend?: TurnActions["resend"];
  fork?: TurnActions["fork"];
}) {
  // Comme OneApp, seul un tour terminé se replie derrière son résumé ; un tour en cours, arrêté ou en erreur montre
  // tout son travail. La réponse finale reste visible sous le résumé.
  const t = useT();
  const completed = turn.status === "done";
  const final = finalMessage(turn);
  const blocks = blocksOf(final ? turn.items.filter((item) => item !== final) : turn.items);
  const finalBlocks: Block[] = final
    ? [{ key: final.id, message: splitSubject(final.content).marked, occurredAt: final.occurredAt }]
    : [];
  const onResend = resend
    ? () => void resend(conversationId, turn.id).catch(report(t.agent.transcript.notResent))
    : undefined;
  const forkFrom = (from: "user" | "reply") =>
    fork &&
    void fork(conversationId, turn.id, from)
      .then((result) => {
        const forked = result as { id?: string; draft?: UserMessage } | undefined;
        if (forked?.id && forked.draft) return restoreMessageDraft(forked.id, forked.draft);
      })
      .catch(report(t.agent.transcript.forkFailed));
  const onForkUser = fork ? () => forkFrom("user") : undefined;
  const onFork = fork ? () => forkFrom("reply") : undefined;
  const images = completed ? producedImages(turn) : [];
  const files = completed ? producedFiles(turn) : [];
  const captures = pageCaptures(turn);
  const meetings = meetingCards(turn);
  const verification = turnVerification(turn);
  const entryProps = { cwd, onQuote, onFork, onOpenFile };
  const live = working && turn.status === "running" && turn.endedAt === undefined ? working : undefined;
  // Un seul signe de travail : la ligne des outils le porte, sinon les neuf carrés seuls. Un accord attendu se dit à part.
  const liveTools = Boolean(
    live &&
      !live.approvals.length &&
      (blocks.at(-1)?.activities || blocks.some((block) => block.activities?.some(isRunning))),
  );
  return (
    <>
      {/* Comme OneApp : une relance reprend le même message, sa bulle n’est pas redessinée. */}
      {turn.retryOf ? null : <UserEntry turn={turn} cwd={cwd} onResend={onResend} onFork={onForkUser} />}
      {routing ? <RoutingLine entry={routing} /> : null}
      {!completed ? (
        <>
          <Entries blocks={blocks} {...(liveTools ? { liveSince: turn.startedAt } : {})} {...entryProps} />
          <PageCaptures captures={captures} />
          <MeetingCards cards={meetings} report={report} />
          {live && !liveTools ? <TurnStatus turn={turn} runtime={live} /> : null}
        </>
      ) : (
        <>
          <TurnWork turn={turn} blocks={blocks} {...entryProps} />
          <PageCaptures captures={captures} />
          <MeetingCards cards={meetings} report={report} />
          {/* La preuve se lit avant le compte rendu qu’elle confirme : « c’est livré » n’est jamais seul. Sans
              vérification, seul le dernier tour le dit (un tour orienté se poursuit dans le suivant). */}
          {verification && (verification.source || last) ? <VerificationNote verification={verification} /> : null}
          {final ? (
            <Entries
              blocks={finalBlocks}
              timestamp={turn.endedAt}
              files={files}
              conversationId={conversationId}
              heard={heard}
              {...entryProps}
            />
          ) : null}
          <ConversationImages images={images} label={t.agent.transcript.turnImages} />
          {final ? null : <ConversationFiles files={files} label={t.agent.transcript.turnFiles} />}
        </>
      )}
      {/* Comme OneApp : l’arrêt et l’erreur ne se lisent qu’en bas de la conversation, tant qu’elle en reste là. */}
      {last && turn.status === "cancelled" ? (
        <Alert tone="warning" announce>
          {t.agent.transcript.stopped}
        </Alert>
      ) : last && turn.error ? (
        <Alert tone="danger" action={{ label: t.agent.transcript.retryMessage, onPress: onRetry }}>
          {turn.error}
        </Alert>
      ) : null}
    </>
  );
});

/** Verdict de la vérification du tour (`Alert` de Socle) : « Vérifié » en succès, « Non vérifié » en alerte. */
function VerificationNote({ verification }: { verification: TurnVerification }) {
  const t = useT();
  return (
    <Alert
      tone={verification.verified ? "success" : "warning"}
      title={verification.verified ? t.agent.transcript.verified : t.agent.transcript.notVerified}
    >
      {verification.text}
    </Alert>
  );
}

function report(title: string) {
  return (error: unknown) => notify({ title, description: errorMessage(error), tone: "error" });
}

function QuestionCard({ conversation, question }: { conversation: string; question: AgentQuestion }) {
  const answer = useAgents((state) => state.answerQuestion);
  return (
    <PlacementCard
      payload={question.payload}
      onSubmit={(result) => void answer(conversation, question.requestId, result)}
      onCancel={() =>
        void answer(conversation, question.requestId, null, "L’utilisateur a annulé le placement de la page.")
      }
    />
  );
}

/**
 * Question de l’agent ou autorisation attendue, reprise de OneApp, où elle se pose dans le pied de la page, au-dessus
 * de la saisie (zone `question` de `ChatPage`). Rien quand aucune réponse n’est attendue.
 */
export function ConversationQuestion({
  conversation,
  runtime,
}: {
  conversation: Conversation;
  runtime: ConversationRuntime;
}) {
  const t = useT();
  const answerApproval = useAgents((state) => state.answerApproval);
  const question = agentQuestion(conversation, runtime);
  const permission = runtime.approvals[0];
  if (!question && !permission) return null;
  const { id } = conversation;
  return (
    <AgentQuestionCard
      key={`${id}:${conversation.turns.at(-1)?.id ?? ""}:${permission?.id ?? ""}`}
      question={question}
      permission={permission as ApprovalRequest | undefined}
      disabled={!permission && runtime.status !== "idle"}
      onAnswer={(text) => {
        void sendUserWords(id, text, () => sendUserMessage(id, { text, attachments: [], contexts: [] })).catch(
          report(t.agent.transcript.notSent),
        );
      }}
      onRespond={(optionId) =>
        permission && void answerApproval(id, permission.id, optionId).catch(report(t.agent.transcript.answerNotSent))
      }
    />
  );
}

const restingRuntime: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };

/** Ce qui a été demandé à un travail de fond : par une automatisation, ou par l’agent qui a confié la tâche. */
function WorkRequest({ header, turn }: { header: ConversationHeader; turn: Turn }) {
  const names = knownAgents(rosterStore.useStore((state) => state.data));
  const asker = useAgents((state) => state.headers.find(({ id }) => id === header.parent)?.agent ?? "alfred");
  const worker = useAgents((state) => workAgent(state.headers, header));
  const nameOf = (id: string) => names.find((agent) => agent.id === id)?.name ?? id;
  return (
    <AgentMessage
      from={isAutomationRun(header) ? conversationLabel(header, names) : nameOf(asker)}
      to={header.parent ? conversationLabel(header, names) : nameOf(worker)}
      nature="task"
      text={<AgentMarkdown text={turn.user.text} cwd={header.cwd} />}
      time={formatDateTimeShort(turn.startedAt)}
      dateTime={new Date(turn.startedAt).toISOString()}
      defaultExpanded={false}
    />
  );
}

/** Tout ce qu’a fait un travail fini : ses demandes, son travail replié, ses réponses. Lu au dépli seulement. */
function WorkDetail({ header, onOpenFile }: { header: ConversationHeader; onOpenFile: (path: string) => void }) {
  const t = useT();
  const { id, cwd } = header;
  const conversation = useAgents((state) => state.loaded[id]);
  const ensureLoaded = useAgents((state) => state.ensureLoaded);
  useEffect(() => void ensureLoaded(id), [ensureLoaded, id]);
  // Fini, mais pas encore relu : « Travail en cours » ferait croire qu’il tourne (AP-66).
  if (!conversation) return <SocleText>{header.preview || t.agent.chat.loading}</SocleText>;
  return (
    <Stack gap={8}>
      {conversation.turns.map((turn) => {
        const final = finalMessage(turn);
        const blocks = blocksOf(final ? turn.items.filter((item) => item !== final) : turn.items);
        return (
          <Stack key={turn.id} gap={8}>
            <WorkRequest header={header} turn={turn} />
            <TurnWork turn={turn} blocks={blocks} cwd={cwd} onQuote={() => undefined} onOpenFile={onOpenFile} />
            {final ? (
              <AgentMarkdown
                text={withoutAgentQuestion(splitContract(splitSubject(final.content).text).text)}
                cwd={cwd}
              />
            ) : null}
            {turn.error ? <Alert tone="danger">{turn.error}</Alert> : null}
          </Stack>
        );
      })}
    </Stack>
  );
}

/** Un travail de fond en cours : ce qui l’a lancé, son étape, depuis quand, et « Arrêter » (AP-66). */
function RunningWork({
  id,
  title,
  step,
  startedAt,
  onStop,
}: {
  id: string;
  title: string;
  step?: string;
  startedAt: number;
  onStop: () => Promise<void>;
}) {
  return (
    <BackgroundTasks
      label={title}
      tasks={[{ id, title, kind: "agent", startedAt, onStop, ...(step ? { step } : {}) }]}
    />
  );
}

/**
 * Travail de fond de l’agent dans son fil (AP-48) : en cours, il se suit en direct, avec son accord à donner, et
 * s’arrête ; fini, il devient un compte rendu, et tout son travail se lit au dépli.
 */
const BackgroundEntry = memo(function BackgroundEntry({
  header,
  open,
  onQuote,
  onOpenFile,
}: {
  header: ConversationHeader;
  open: boolean;
  onQuote: (text: string) => void;
  onOpenFile: (path: string) => void;
}) {
  const conversation = useAgents((state) => state.loaded[header.id]);
  const runtime = useAgents((state) => state.runtime[header.id]) ?? restingRuntime;
  const title = useConversationLabel(header) ?? header.title;
  const turn = conversation?.turns.at(-1);
  if (conversation && turn?.status === "running" && runtime.status !== "idle")
    return (
      <Stack gap={8}>
        <WorkRequest header={header} turn={turn} />
        <Entries
          blocks={blocksOf(turn.items)}
          cwd={header.cwd}
          liveSince={turn.startedAt}
          onQuote={onQuote}
          onOpenFile={onOpenFile}
        />
        <RunningWork
          id={header.id}
          title={title}
          step={workingLabel(turn, runtime)}
          startedAt={turn.startedAt}
          onStop={() => stopWork(header)}
        />
        <ConversationQuestion conversation={conversation} runtime={runtime} />
      </Stack>
    );
  // Une autre fenêtre le fait tourner : son détail n’est pas ici, mais il s’arrête d’ici.
  if (header.lastStatus === "running")
    return (
      <RunningWork
        id={header.id}
        title={title}
        startedAt={turn?.startedAt ?? header.updatedAt}
        onStop={() => stopWork(header)}
      />
    );
  const endedAt = turn?.endedAt ?? header.updatedAt;
  return (
    <AgentReport
      agent={title}
      status={workOutcome(header, conversation)}
      {...(turn?.endedAt ? { durationMs: turn.endedAt - turn.startedAt, toolCount: turnToolCount(turn) } : {})}
      summary={<WorkDetail header={header} onOpenFile={onOpenFile} />}
      {...(header.pendingQuestion ? { questions: [{ id: "question", text: header.pendingQuestion }] } : {})}
      time={formatDateTimeShort(endedAt)}
      dateTime={new Date(endedAt).toISOString()}
      defaultExpanded={open}
    />
  );
});

/**
 * Une demande de la pastille partie seule chez un agent (AP-91) : elle n’a pas de tour dans le fil d’Alfred. Les mots
 * de l’utilisateur s’y lisent quand même, avec ce que l’aiguilleur en a fait.
 */
const RoutedRequest = memo(function RoutedRequest({ entry, cwd }: { entry: Routing; cwd: string }) {
  return (
    // Aucune réponse ne suit : l’espace dessous rend la ligne à sa demande, pas à la suivante.
    <Stack padding={{ bottom: 24 }}>
      <UserBubble
        message={{ text: entry.text, attachments: [], contexts: [] }}
        cwd={cwd}
        meta={<Time value={entry.at} />}
        actions={<MessageActions content={entry.text} />}
      />
      <RoutingLine entry={entry} />
    </Stack>
  );
});

/** Ce qui se range entre les tours : un échange entre agents, un travail de fond, ou une demande partie seule. */
type Aside = {
  id: string;
  at: number;
  trace?: AgentTrace;
  work?: ConversationHeader;
  open?: boolean;
  routed?: Routing;
};

const NO_WORK: readonly ConversationHeader[] = [];
const NO_PASSAGES: readonly RunningPassage[] = [];
const NO_ROUTING: readonly Routing[] = [];

/** Une tâche d’un worker d’Alfred se lit dans son compte rendu : ses traces la répéteraient. */
function asidesOf(
  traces: readonly AgentTrace[],
  work: readonly ConversationHeader[],
  alone: readonly Routing[],
): Aside[] {
  const shown = work.some((header) => header.parent)
    ? traces.filter((trace) => trace.from !== "worker" && trace.to !== "worker")
    : traces;
  return [
    ...alone.map((routed) => ({ id: `routed:${routed.id}`, at: routed.at, routed })),
    ...shown.map((trace) => ({ id: trace.id, at: trace.at, trace })),
    ...work.map((header, index) => ({
      id: header.id,
      at: header.createdAt,
      work: header,
      open: index >= work.length - OPEN_REPORTS,
    })),
  ].sort((left, right) => left.at - right.at);
}

/** Le début du fil est en archive (AP-122) : ce qui datait de ces échanges ne s’entasse pas au-dessus du premier gardé. */
function since({ archivedUntil, turns }: Conversation, asides: Aside[]): Aside[] {
  const first = turns[0]?.startedAt;
  return archivedUntil && first ? asides.filter((aside) => aside.at >= first || aside.at > archivedUntil) : asides;
}

/**
 * Relevé d’une conversation (`ChatTranscript` de Socle) : chaque tour, puis les cartes de placement. Ses images se
 * parcourent ensemble, aux flèches (`ImageViewerScope`). Il suit le bas tant que l’utilisateur y reste, et s’y
 * recolle à l’ouverture et à chaque envoi. La question de l’agent se pose hors
 * du relevé, au-dessus de la saisie (`ConversationQuestion`).
 */
export function Transcript({
  conversation,
  runtime,
  context,
  traces,
  routing = NO_ROUTING,
  work = NO_WORK,
  passages = NO_PASSAGES,
}: {
  conversation: Conversation;
  runtime: ConversationRuntime;
  /** Ligne de contexte en tête du relevé (« Depuis {origine} · {date} »), le modèle en infobulle. */
  context?: { modelLabel?: string };
  /** Traces des échanges entre agents, rangées entre les tours par l’heure (fil d’Alfred, AP-16). */
  traces?: readonly AgentTrace[];
  /** Demandes de la pastille vues par l’aiguilleur (fil d’Alfred, AP-91). */
  routing?: readonly Routing[];
  /** Travaux de fond de l’agent, à leur heure dans son fil (AP-48). */
  work?: readonly ConversationHeader[];
  /** Passages en cours sans conversation, à la fin du fil (AP-66). */
  passages?: readonly RunningPassage[];
}) {
  const t = useT();
  const retry = useAgents((state) => state.retry);
  const resend = useAgents((state) => state.resend);
  const fork = useAgents((state) => state.fork);
  const sent = useAgents((state) => state.follow?.[conversation.id] ?? 0);
  const { id: conversationId, cwd, turns } = conversation;
  const heard = useHeard(conversationId, turns, replyText);
  const label = useConversationLabel(conversation) ?? conversation.title;

  // Tout le fil va au relevé, qui ne monte que l’écran et ses abords (socle-ui 4, D-697) : une longue conversation
  // s’ouvre aussi vite qu’une courte et se remonte jusqu’au début sans rien recharger.
  const routed = routing.length ? placeRouting(turns, routing) : undefined;
  // La ligne de l’aiguilleur prend la place de la trace « Alfred → Mails ».
  const told = routed ? traces?.filter((trace) => !routed.traces.has(trace.id)) : traces;
  const placed =
    told?.length || work.length || routed?.alone.length
      ? placeTraces(turns, since(conversation, asidesOf(told ?? [], work, routed?.alone ?? NO_ROUTING)))
      : undefined;

  const lastTurn = turns.at(-1);

  const onQuote = (text: string) =>
    window.dispatchEvent(new CustomEvent(QUOTE_EVENT, { detail: { conversationId, text } }));
  const onOpenFile = (path: string) => void followLink(path, cwd);
  const onRetry = () => void retry(conversationId).catch(report(t.agent.transcript.notSent));
  const resources: ConversationResources = {
    loadImage: (reference: string) => loadConversationImage(cwd, reference),
    conversation: conversationId,
    cwd,
    files: conversationFileActions(cwd),
    openFile: (reference: string) => openFileTab(conversationId, reference),
    quote: onQuote,
    ask: (text: string) => sendUserMessage(conversationId, { text, attachments: [], contexts: [] }),
    openView: (href: string) => void followViewLink(conversationId, href),
  };
  const working = lastTurn?.status === "running" && runtime.status !== "idle" ? runtime : undefined;
  // Tant que l’agent répond ou qu’un message attend, aucune fin n’est annoncée.
  const settled = conversationSettled(conversation, runtime);

  // Chaque élément du fil est un enfant direct du relevé, à clé stable : traces, tours, envois en cours, cartes de
  // placement. Les fournisseurs l’entourent.
  const entries: ReactNode[] = [];
  const pushAside = ({ id, trace, work: header, open, routed: request }: Aside) => {
    if (request) entries.push(<RoutedRequest key={id} entry={request} cwd={cwd} />);
    if (trace) entries.push(<TraceLine key={id} trace={trace} conversation={conversationId} cwd={cwd} />);
    if (header)
      entries.push(
        <BackgroundEntry key={id} header={header} open={open === true} onQuote={onQuote} onOpenFile={onOpenFile} />,
      );
  };
  for (const aside of placed?.before ?? []) pushAside(aside);
  turns.forEach((turn, index) => {
    const last = index === turns.length - 1;
    entries.push(
      <TurnView
        key={turn.id}
        conversationId={conversationId}
        cwd={cwd}
        turn={turn}
        last={last}
        working={last ? working : undefined}
        routing={routed?.byTurn.get(turn.id)}
        heard={heard.get(turn.id)}
        onQuote={onQuote}
        onOpenFile={onOpenFile}
        onRetry={onRetry}
        resend={resend}
        fork={fork}
      />,
    );
    for (const aside of placed?.after.get(turn.id) ?? []) pushAside(aside);
  });
  for (const { id, name, trigger, startedAt } of passages) {
    entries.push(
      <RunningWork
        key={`passage:${id}`}
        id={id}
        title={t.automations.conversationTitle(name)}
        {...(trigger ? { step: trigger } : {})}
        startedAt={startedAt}
        onStop={() => stopPassage(id)}
      />,
    );
  }
  for (const item of runtime.queued) {
    if (item.sending) entries.push(<LeavingEntry key={item.id} cwd={cwd} item={item} />);
  }
  for (const placement of runtime.questions) {
    entries.push(<QuestionCard key={placement.requestId} conversation={conversationId} question={placement} />);
  }

  return (
    <ErrorBoundary resetKey={conversationId}>
      <ConversationResourcesContext.Provider value={resources}>
        {/* Toutes les images du fil forment une seule suite : ← → passent d’un message à l’autre (D-614). */}
        <ImageViewerScope>
          <ChatTranscript
            label={t.agent.conversationOf(label)}
            context={context ? contextLine(conversation) : undefined}
            contextDetail={context?.modelLabel}
            // Une conversation ouverte part du bas ; un envoi de l’utilisateur l’y recolle, même s’il était remonté.
            followKey={`${conversationId}:${sent}`}
            // Position de lecture gardée par conversation : en revenant d’une page, au même endroit, ou en bas (D-397).
            scrollKey={conversationId}
            marks={marksOf(turns)}
            isWorking={working !== undefined}
            announce={settled && lastTurn?.status === "done" ? t.agent.transcript.answerDone : ""}
          >
            {entries}
          </ChatTranscript>
        </ImageViewerScope>
      </ConversationResourcesContext.Provider>
    </ErrorBoundary>
  );
}

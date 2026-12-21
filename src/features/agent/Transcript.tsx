import { ChevronDown, ChevronUp, Undo2 } from "lucide-react";
import { memo, type ReactNode, useEffect, useState } from "react";
import {
  AgentMessage,
  AgentReport,
  Alert,
  AttachmentChip,
  AttachmentList,
  BackgroundTasks,
  Button,
  ChatMessage,
  ChatTranscript,
  DiffStat,
  ErrorBoundary,
  ImageViewerScope,
  isLongPaste,
  Link,
  MentionText,
  MessageActions,
  Text as SocleText,
  Stack,
  useConfirm,
  WorkStatus,
  WorkSummary,
} from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { knownAgents, rosterStore } from "../roster/store";
import { TraceLine } from "../roster/TraceLine";
import { type AgentTrace, placeTraces } from "../roster/traces";
import { Activities, type Activity, hasActivityOutput } from "./Activities";
import { isAutomationRun, OPEN_REPORTS, splitContract, workAgent, workOutcome } from "./backgroundWork";
import { restoreMessageDraft } from "./Composer";
import { followViewLink } from "./conversationViews";
import { followLink } from "./files";
import type { ApprovalRequest } from "./harness";
import { activityImageOutput, loadConversationImage, referencedLocalImages } from "./lib/chatImages";
import { mentionReferences } from "./lib/composerReferences";
import { referencedLocalFiles } from "./lib/conversationFileKinds";
import { type Delivery, deliveryLabel, formatDateTimeShort } from "./lib/delivery";
import { pageCaptures } from "./lib/pageCaptures";
import { type TurnVerification, turnVerification } from "./lib/verification";
import {
  type AgentQuestion,
  type Conversation,
  type ConversationHeader,
  type ConversationRuntime,
  isNotice,
  type QueuedMessage,
  type Turn,
  type TurnItem,
  type UserMessage,
} from "./model";
import { PlacementCard } from "./PlacementCard";
import type { RunningPassage } from "./passages";
import { stopPassage, stopWork } from "./stopWork";
import { undoable, useAgents } from "./store";
import { AgentMarkdown } from "./transcript/AgentMarkdown";
import { AgentQuestionCard } from "./transcript/AgentQuestionCard";
import { agentQuestion, withoutAgentQuestion } from "./transcript/agentQuestions";
import { ChatAttachments } from "./transcript/ChatAttachments";
import { ConversationFiles } from "./transcript/ConversationFiles";
import { ConversationImages } from "./transcript/ConversationImages";
import { conversationFileActions } from "./transcript/fileActions";
import { PageCaptures } from "./transcript/PageCaptures";
import { type ConversationResources, ConversationResourcesContext } from "./transcript/resources";
import { noteUserWords } from "./userWords";

/*
 * Relevé d’une conversation, repris de `ChatTranscript` de OneApp : le message de l’utilisateur en bulle à droite,
 * puis le travail de l’agent replié derrière son résumé (« A travaillé pendant 12 s · 3 outils appelés ») et sa
 * réponse finale en clair, les images et fichiers du tour. Le bilan des fichiers modifiés, avec « Annuler cette
 * modification », ne vient qu’à la fin d’une suite de messages enchaînés et couvre toute la suite. La question de
 * l’agent ou l’autorisation attendue se pose dans une carte au-dessus de la saisie.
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
      if (item.content.trim()) result.push({ key: item.id, message: item.content, occurredAt: item.occurredAt });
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
    if (item.kind === "message" && item.content.trim()) return item;
  }
  return undefined;
}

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

/**
 * Images remises par l’agent ou générées, visibles sous le tour hors du détail : les images lues par les outils
 * (une photo jointe par l’utilisateur) ne sont pas des livrables à répéter sous la réponse.
 */
export function producedImages(turn: Turn): string[] {
  return turn.items.flatMap((item) =>
    item.kind === "activity" && (item.title === "Génération d’image" || item.title === "Image de l’agent")
      ? [...(item.images ?? []), ...activityImageOutput(item.content ?? "").images]
      : [],
  );
}

export function producedFiles(turn: Turn): string[] {
  return turn.items.flatMap((item) => (item.kind === "activity" ? (item.files ?? []) : []));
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

const AssistantEntry = memo(function AssistantEntry({
  content,
  cwd,
  timestamp,
  onQuote,
  onFork,
}: {
  content: string;
  cwd: string;
  timestamp?: number;
  onQuote: (text: string) => void;
  onFork?: () => void;
}) {
  const t = useT();
  const shown = withoutAgentQuestion(splitContract(content).text);
  const citedImages = referencedLocalImages(shown);
  const citedFiles = referencedLocalFiles(shown);
  return (
    <ChatMessage
      role="assistant"
      author="Alfred"
      actions={<MessageActions content={shown} onQuote={onQuote} onFork={onFork} />}
      meta={
        timestamp !== undefined && Number.isFinite(new Date(timestamp).getTime()) ? <Time value={timestamp} /> : null
      }
    >
      <AgentMarkdown text={shown} cwd={cwd} />
      <ConversationImages images={citedImages} label={t.agent.transcript.citedImages} />
      <ConversationFiles files={citedFiles} label={t.agent.transcript.citedFiles} />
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
  timestamp,
  onQuote,
  onFork,
  onOpenFile,
}: {
  blocks: Block[];
  cwd: string;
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
        onQuote={onQuote}
        onFork={onFork}
      />
    ) : (
      <Activities key={block.key} activities={block.activities ?? []} onOpenFile={onOpenFile} />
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
 * pendant qu’il travaille, pas seulement dans le bilan.
 */
export function workingLabel(turn: Turn, runtime: ConversationRuntime): string {
  const label = runningLabel(turn, runtime);
  const count = turnToolCount(turn);
  return count ? messages().agent.transcript.withToolCalls(label, count) : label;
}

type ChangedFile = { path: string; added: number | null; removed: number | null };

/**
 * Délai au-delà duquel un message ne continue plus le précédent. Un message mis en file ou glissé dans la réponse
 * part dès la fin du tour d’avant ; un message envoyé juste après sa fin continue aussi la suite.
 */
export const CHAINED_TURN_GAP = 2 * 60_000;

/** Suites de tours enchaînés : chaque tour parti moins de `CHAINED_TURN_GAP` après la fin du précédent le continue. */
export function turnSequences(turns: readonly Turn[]): Turn[][] {
  const sequences: Turn[][] = [];
  for (const turn of turns) {
    const sequence = sequences.at(-1);
    const previous = sequence?.at(-1);
    const chained =
      previous !== undefined &&
      (previous.endedAt === undefined || turn.startedAt - previous.endedAt <= CHAINED_TURN_GAP);
    if (sequence && chained) sequence.push(turn);
    else sequences.push([turn]);
  }
  return sequences;
}

/** La conversation en a fini : l’agent ne répond plus, aucun tour ne tourne, aucun message n’attend dans la file. */
function conversationSettled(conversation: Conversation, runtime: ConversationRuntime): boolean {
  return runtime.status === "idle" && !runtime.queued.length && conversation.turns.at(-1)?.status !== "running";
}

/**
 * Bilans des modifications, rangés sous le dernier tour de chaque suite : une suite qui continue n’en a pas encore,
 * pour que rien ne marque une fin entre deux messages qui s’enchaînent. Y figurent les tours annulables (deux photos de
 * l’espace, ou un commit d’avant les photos), et ceux qui ont travaillé sans pouvoir être annulés (espace sans git).
 */
function changeSummaries(turns: readonly Turn[], settled: boolean): Map<string, Turn[]> {
  const summaries = new Map<string, Turn[]>();
  const sequences = turnSequences(turns);
  sequences.forEach((sequence, index) => {
    if (index === sequences.length - 1 && !settled) return;
    const changed = sequence.filter(
      (turn) =>
        undoable(turn) ||
        (turn.undoUnavailable && turn.items.some((item) => item.kind === "activity" && !isNotice(item))),
    );
    const last = sequence.at(-1);
    if (changed.length && last) summaries.set(last.id, changed);
  });
  return summaries;
}

/**
 * Fichiers modifiés par un ou plusieurs tours, dans l’ordre où ils l’ont été, avec leurs lignes ajoutées et retirées
 * cumulées quand elles sont connues pour chaque tour qui les a touchés.
 */
export function changedFilesOf(turns: Turn | readonly Turn[]): ChangedFile[] {
  const files = new Map<string, ChangedFile>();
  for (const turn of Array.isArray(turns) ? turns : [turns as Turn]) {
    for (const path of turn.changedFiles ?? []) {
      const lines = turn.changedLines?.[path];
      const known = files.get(path);
      if (!known) files.set(path, { path, added: lines?.added ?? null, removed: lines?.removed ?? null });
      else
        files.set(path, {
          path,
          added: known.added === null || !lines ? null : known.added + lines.added,
          removed: known.removed === null || !lines ? null : known.removed + lines.removed,
        });
    }
  }
  return [...files.values()];
}

/** Bilans de `summaries`, où chaque suite inchangée reprend le tableau de `previous` ; `previous` s’il n’y a rien de neuf. */
function stableSummaries(previous: Map<string, Turn[]>, summaries: Map<string, Turn[]>): Map<string, Turn[]> {
  const stable = new Map<string, Turn[]>();
  let same = previous.size === summaries.size;
  for (const [id, turns] of summaries) {
    const known = previous.get(id);
    const kept =
      known && known.length === turns.length && known.every((turn, index) => turn === turns[index]) ? known : turns;
    if (kept !== known) same = false;
    stable.set(id, kept);
  }
  return same ? previous : stable;
}

/**
 * Garde le même tableau tant que la suite garde les mêmes tours : les tours terminés ne sont pas redessinés. Les
 * bilans précédents sont un état, mis à jour pendant l’affichage quand ils changent (état dérivé, sans ref).
 */
function useStableSummaries(summaries: Map<string, Turn[]>): Map<string, Turn[]> {
  const [previous, setPrevious] = useState(() => new Map<string, Turn[]>());
  const stable = stableSummaries(previous, summaries);
  if (stable !== previous) setPrevious(stable);
  return stable;
}

/**
 * Bilan des fichiers de l’espace modifiés par une suite de tours, repris de `ChangeSummary` de OneApp : nombre de
 * fichiers, total « +a −r », trois fichiers puis « Afficher N de plus », chemins cliquables, « — » si inconnu ; avec
 * l’annulation propre à Alfred, qui défait toute la suite.
 */
function ChangeSummary({ conversationId, turns }: { conversationId: string; turns: Turn[] }) {
  const t = useT();
  const undoTurns = useAgents((state) => state.undoTurns);
  const spacePath = useShell((state) => state.snapshot?.path);
  const confirm = useConfirm();
  const [expanded, setExpanded] = useState(false);
  const files = changedFilesOf(turns);
  const visible = expanded ? files : files.slice(0, 3);
  const complete = files.length > 0 && files.every((file) => file.added !== null && file.removed !== null);
  const added = files.reduce((sum, file) => sum + (file.added ?? 0), 0);
  const removed = files.reduce((sum, file) => sum + (file.removed ?? 0), 0);
  // Un tour sans photo (espace sans git) ne s’annule pas : la carte le dit, sans action.
  const blocked = turns.find((turn) => !undoable(turn))?.undoUnavailable;
  // Les chemins des fichiers sont relatifs à l’espace.
  const openFile = (path: string) => void followLink(path, spacePath ?? "");
  const undo = async () => {
    const accepted = await confirm({
      title: t.agent.transcript.undoTitle,
      message: t.agent.transcript.undoMessage(turns.length > 1),
      confirmLabel: t.agent.transcript.undoConfirm,
    });
    if (!accepted) return;
    try {
      await undoTurns(
        conversationId,
        turns.map((turn) => turn.id),
      );
    } catch (error) {
      notify({
        title: t.agent.transcript.undoFailed,
        description: errorMessage(error),
        tone: "error",
      });
    }
  };
  return (
    <Stack as="section" aria-label={t.agent.transcript.changesLabel}>
      {/* Pas de carte (`coquille.json`, « jamais de cartes ») : un titre, l’annulation à côté, puis les fichiers. */}
      <Stack gap={8}>
        <Stack direction="row" justify="between" align="center" gap={12}>
          <SocleText as="h3">
            {files.length
              ? t.agent.transcript.changedFiles(files.length)
              : blocked
                ? t.agent.transcript.undoFailed
                : t.agent.transcript.workspaceChanged}
          </SocleText>
          {blocked ? null : (
            <Button size="sm" variant="subtle" icon={<Undo2 size={14} />} onPress={() => void undo()}>
              {t.agent.transcript.undoAction}
            </Button>
          )}
        </Stack>
        {blocked}
        {complete ? <DiffStat added={added} removed={removed} /> : null}
        {files.length ? (
          // Un fichier par ligne, avec ses compteurs.
          <Stack as="ul" aria-label={t.agent.transcript.changedFilesList}>
            {visible.map(({ path, added: fileAdded, removed: fileRemoved }) => (
              <Stack as="li" key={path} direction="row" align="baseline" justify="between" gap={12} padding={{ y: 4 }}>
                <Link onPress={() => openFile(path)}>{path}</Link>
                {fileAdded === null || fileRemoved === null ? (
                  "—"
                ) : (
                  <DiffStat added={fileAdded} removed={fileRemoved} />
                )}
              </Stack>
            ))}
          </Stack>
        ) : null}
        {files.length > 3 ? (
          <Button
            size="sm"
            variant="subtle"
            icon={expanded ? <ChevronUp size={15} /> : <ChevronDown size={15} />}
            onPress={() => setExpanded(!expanded)}
          >
            {expanded ? t.agent.transcript.showLess : t.agent.transcript.showMore(files.length - 3)}
          </Button>
        ) : null}
      </Stack>
    </Stack>
  );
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
  // Un contexte caché (pour l’agent seul) ne s’affiche pas dans le relevé.
  const contexts = message.contexts.filter((context) => !context.hidden);
  const mentions = mentionReferences(references ?? []);
  const pieces =
    attachments.length || contexts.length ? (
      <>
        {attachments.length ? <ChatAttachments attachments={attachments} /> : null}
        <AttachmentList>
          {contexts.map((context) => (
            <AttachmentChip key={context.id} kind="text" name={context.title} text={context.text} />
          ))}
        </AttachmentList>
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
  onQuote,
  onOpenFile,
  onRetry,
  resend,
  fork,
  changes,
}: {
  conversationId: string;
  cwd: string;
  turn: Turn;
  last: boolean;
  /** Tours de la suite qui finit ici et qui ont modifié l’espace : leur bilan se montre sous ce tour. */
  changes?: Turn[];
  /** État du travail en cours, pour le dernier tour pendant une réponse. */
  working?: string;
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
  const finalBlocks: Block[] = final ? [{ key: final.id, message: final.content, occurredAt: final.occurredAt }] : [];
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
  const verification = turnVerification(turn);
  const entryProps = { cwd, onQuote, onFork, onOpenFile };
  return (
    <>
      {/* Comme OneApp : une relance reprend le même message, sa bulle n’est pas redessinée. */}
      {turn.retryOf ? null : <UserEntry turn={turn} cwd={cwd} onResend={onResend} onFork={onForkUser} />}
      {!completed ? (
        <>
          <Entries blocks={blocks} {...entryProps} />
          <PageCaptures captures={captures} />
          {working && turn.status === "running" && turn.endedAt === undefined ? (
            <WorkStatus startedAt={turn.startedAt} label={working} />
          ) : null}
        </>
      ) : (
        <>
          <WorkSummary durationMs={(turn.endedAt ?? turn.startedAt) - turn.startedAt} toolCount={turnToolCount(turn)}>
            {blocks.length ? <Entries blocks={blocks} {...entryProps} /> : null}
          </WorkSummary>
          <PageCaptures captures={captures} />
          {/* La preuve se lit avant le compte rendu qu’elle confirme : « c’est livré » n’est jamais seul. Sans
              vérification, seul le dernier tour le dit (un tour orienté se poursuit dans le suivant). */}
          {verification && (verification.source || last) ? <VerificationNote verification={verification} /> : null}
          {final ? <Entries blocks={finalBlocks} timestamp={turn.endedAt} {...entryProps} /> : null}
          <ConversationImages images={images} label={t.agent.transcript.turnImages} />
          <ConversationFiles files={files} label={t.agent.transcript.turnFiles} />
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
      {changes ? <ChangeSummary conversationId={conversationId} turns={changes} /> : null}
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
  const send = useAgents((state) => state.send);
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
        noteUserWords(id, text);
        void send(id, { text, attachments: [], contexts: [] }).catch(report(t.agent.transcript.notSent));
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
      from={isAutomationRun(header) ? header.title : nameOf(asker)}
      to={header.taskKey ?? nameOf(worker)}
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
            {blocks.length ? (
              <WorkSummary
                durationMs={(turn.endedAt ?? turn.startedAt) - turn.startedAt}
                toolCount={turnToolCount(turn)}
              >
                <Entries blocks={blocks} cwd={cwd} onQuote={() => undefined} onOpenFile={onOpenFile} />
              </WorkSummary>
            ) : null}
            {final ? <AgentMarkdown text={withoutAgentQuestion(splitContract(final.content).text)} cwd={cwd} /> : null}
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
  const turn = conversation?.turns.at(-1);
  if (conversation && turn?.status === "running" && runtime.status !== "idle")
    return (
      <Stack gap={8}>
        <WorkRequest header={header} turn={turn} />
        <Entries blocks={blocksOf(turn.items)} cwd={header.cwd} onQuote={onQuote} onOpenFile={onOpenFile} />
        <RunningWork
          id={header.id}
          title={header.title}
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
        title={header.title}
        startedAt={turn?.startedAt ?? header.updatedAt}
        onStop={() => stopWork(header)}
      />
    );
  const endedAt = turn?.endedAt ?? header.updatedAt;
  return (
    <AgentReport
      agent={header.taskKey ?? header.title}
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

/** Ce qui se range entre les tours : un échange entre agents, ou un travail de fond. */
type Aside = { id: string; at: number; trace?: AgentTrace; work?: ConversationHeader; open?: boolean };

const NO_WORK: readonly ConversationHeader[] = [];
const NO_PASSAGES: readonly RunningPassage[] = [];

/** Une tâche d’un worker d’Alfred se lit dans son compte rendu : ses traces la répéteraient. */
function asidesOf(traces: readonly AgentTrace[], work: readonly ConversationHeader[]): Aside[] {
  const shown = work.some((header) => header.parent)
    ? traces.filter((trace) => trace.from !== "worker" && trace.to !== "worker")
    : traces;
  return [
    ...shown.map((trace) => ({ id: trace.id, at: trace.at, trace })),
    ...work.map((header, index) => ({
      id: header.id,
      at: header.createdAt,
      work: header,
      open: index >= work.length - OPEN_REPORTS,
    })),
  ].sort((left, right) => left.at - right.at);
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
  work = NO_WORK,
  passages = NO_PASSAGES,
}: {
  conversation: Conversation;
  runtime: ConversationRuntime;
  /** Ligne de contexte en tête du relevé (« Depuis {origine} · {date} »), le modèle en infobulle. */
  context?: { modelLabel?: string };
  /** Traces des échanges entre agents, rangées entre les tours par l’heure (fil d’Alfred, AP-16). */
  traces?: readonly AgentTrace[];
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

  // Tout le fil va au relevé, qui ne monte que l’écran et ses abords (socle-ui 4, D-697) : une longue conversation
  // s’ouvre aussi vite qu’une courte et se remonte jusqu’au début sans rien recharger.
  const placed = traces?.length || work.length ? placeTraces(turns, asidesOf(traces ?? [], work)) : undefined;

  const lastTurn = turns.at(-1);

  const onQuote = (text: string) =>
    window.dispatchEvent(new CustomEvent(QUOTE_EVENT, { detail: { conversationId, text } }));
  const onOpenFile = (path: string) => void followLink(path, cwd);
  const onRetry = () => void retry(conversationId).catch(report(t.agent.transcript.notSent));
  const resources: ConversationResources = {
    loadImage: (reference: string) => loadConversationImage(cwd, reference),
    files: conversationFileActions(cwd),
    quote: onQuote,
    openView: (href: string) => void followViewLink(conversationId, href),
  };
  const working =
    lastTurn?.status === "running" && runtime.status !== "idle" ? workingLabel(lastTurn, runtime) : undefined;
  // Le bilan ne vient qu’à la fin d’une suite de messages : tant que l’agent répond ou qu’un message attend, rien ne
  // marque de fin.
  const settled = conversationSettled(conversation, runtime);
  const summaries = useStableSummaries(changeSummaries(turns, settled));

  // Chaque élément du fil est un enfant direct du relevé, à clé stable : traces, tours, envois en cours, cartes de
  // placement. Les fournisseurs l’entourent.
  const entries: ReactNode[] = [];
  const pushAside = ({ id, trace, work: header, open }: Aside) => {
    if (trace) entries.push(<TraceLine key={id} trace={trace} />);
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
        onQuote={onQuote}
        onOpenFile={onOpenFile}
        onRetry={onRetry}
        resend={resend}
        fork={fork}
        changes={summaries.get(turn.id)}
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
            label={t.agent.conversationOf(conversation.title)}
            context={context ? contextLine(conversation) : undefined}
            contextDetail={context?.modelLabel}
            // Une conversation ouverte part du bas ; un envoi de l’utilisateur l’y recolle, même s’il était remonté.
            followKey={`${conversationId}:${sent}`}
            // Position de lecture gardée par conversation : en revenant d’une page, au même endroit, ou en bas (D-397).
            scrollKey={conversationId}
            announce={settled && lastTurn?.status === "done" ? t.agent.transcript.answerDone : ""}
          >
            {entries}
          </ChatTranscript>
        </ImageViewerScope>
      </ConversationResourcesContext.Provider>
    </ErrorBoundary>
  );
}

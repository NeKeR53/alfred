/**
 * Fenêtre de la pastille (AP-2, AP-3, AP-58). La barre d’Alfred ne sert qu’à parler : elle écoute, on y écrit, il
 * réfléchit, sinon elle attend. Tout le reste est au-dessus : sa réponse, une question, un résultat, les tâches d’un
 * agent, puis les avatars. Posée en haut de l’écran, la pile s’inverse. La fenêtre suit la hauteur de son contenu, du
 * côté qui ne bouge pas ; l’utilisateur la prend n’importe où, hors d’un bouton ou d’un champ. Tout vient de socle-ui.
 */
import { ArrowUp, ArrowUpRight, Keyboard, Square, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  type FloatingAction,
  FloatingAnswer,
  FloatingCard,
  type FloatingCardItem,
  FloatingDock,
  FloatingPill,
  type FloatingPillState,
  FloatingWindow,
} from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { ALFRED_AGENT } from "../roster/ids";
import { stopSpeaking } from "../voice/api";
import { AgentFaces, AgentTasks, backgroundOf, teamOf, WORKER_AGENT } from "./ActivityPill";
import { openActivity, stopActivity, stopTask, useActivities } from "./activities";
import {
  answerAction,
  answerChoice,
  answerItem,
  cancelMeetingReply,
  closeSurface,
  dragPill,
  openAgent,
  openConversation,
  type PillQuestion,
  type PillView,
  resizePill,
  SHOW_ACTION,
  sayMeetingReply,
  sendDictation,
  showItem,
  silenceLive,
  stopLive,
  submitText,
  undoAction,
  writeInstead,
} from "./api";
import { ALFRED_FACE, cardText, FailureText, fitsPill, type Message, MessageSurface } from "./MessageSurface";
import { escapePill, usePill } from "./store";

const OPEN = "open";
const CLOSE = "close";
/** Action « Arrêter la voix » de la pastille (AP-11). */
const SILENCE = "silence";
/** Action « Terminer » de la conversation vocale continue (AP-12). */
const END_LIVE = "endLive";
/** « Envoyer » pendant la dictée mains libres (AP-34). */
const SEND = "send";
/** « Écrire » pendant la dictée mains libres : le micro se ferme, la saisie s’ouvre (AP-41). */
const WRITE = "write";
/** « Arrêter la voix » pendant la conversation vocale : la pastille réécoute (AP-12). */
const SILENCE_LIVE = "silenceLive";

/** « Dire » et « Annuler » de « Répondre en réunion » (AP-13). */
const MEETING_SAY = "meetingSay";
const MEETING_CANCEL = "meetingCancel";

/** Marge autour du contenu : la surface et son contour de focus restent dans la fenêtre. */
const MARGIN = 16;
/** Un clic bouge un peu : la pastille ne se déplace qu’à partir de là (pixels). */
const DRAG_FROM = 4;

/** L’élément que « Montre-moi » ouvrirait : celui choisi, ou le seul qui a un contenu. */
export function showTarget(question: PillQuestion, selected: string | null): string | null {
  const shown = question.items.filter((item) => item.show);
  if (selected) return shown.some((item) => item.id === selected) ? selected : null;
  return shown.length === 1 ? (shown[0]?.id ?? null) : null;
}

/**
 * Question ou accord : c’est Alfred qui parle à l’utilisateur, pour l’agent nommé au-dessus (AP-56).
 */
function QuestionCard({ question, pending }: { question: PillQuestion; pending: number }) {
  const p = useT().pill;
  const selected = usePill((state) => (state.selected?.question === question.id ? state.selected.item : null));
  const select = usePill((state) => state.select);
  if (question.approval) {
    const labels = { allow: p.approval.allow, allowAlways: p.approval.allowAlways, deny: p.approval.deny };
    // Trois boutons au plus : Autoriser, Refuser, Voir. « Toujours ici » reste dans la conversation (Voir).
    const options = question.approval.options
      .filter((option) => option.kind !== "allowAlways")
      .map((option) => ({
        id: option.id,
        label: labels[option.kind],
        isPrimary: option.kind === "allow",
      }));
    return (
      <FloatingCard
        name={p.name}
        hasFace={false}
        context={question.agent === p.name ? p.approval.context : `${question.agent} · ${p.approval.context}`}
        question={question.question}
        actions={[...options, { id: "__see", label: p.approval.see }]}
        onAction={(id) =>
          void (id === "__see" ? openConversation(question.conversation) : answerAction(question.id, id))
        }
        voiceHint={p.approval.hint}
        pending={pending}
        onClose={() => void closeSurface("question").catch(say)}
      />
    );
  }
  // Alfred parle ; l’agent dont vient la question se nomme au-dessus.
  const context = [question.agent === p.name ? "" : question.agent, question.context].filter(Boolean).join(" · ");
  const shows = question.items.some((item) => item.show);
  const target = showTarget(question, selected);
  const actions = [
    ...question.actions.map((action) => ({ id: action.id, label: action.label, isPrimary: action.primary === true })),
    ...(shows ? [{ id: SHOW_ACTION, label: p.showMe, isDisabled: target === null }] : []),
  ];
  const items: FloatingCardItem[] = question.items.map((item) => ({
    id: item.id,
    title: item.title,
    ...(item.detail ? { detail: item.detail } : {}),
    ...(item.status ? { status: { label: item.status.label, tone: item.status.tone ?? "neutral" } } : {}),
  }));
  const onSelect = (id: string) => {
    // Sans bouton ni contenu à montrer, choisir un élément est la réponse.
    if (question.actions.length === 0 && !question.items.find((item) => item.id === id)?.show) {
      void answerItem(question.id, id);
      return;
    }
    select(question.id, id);
  };
  return (
    <FloatingCard
      name={p.name}
      hasFace={false}
      {...(context ? { context } : {})}
      question={question.question}
      {...(items.length > 0 ? { items, selectedId: selected, onSelect } : {})}
      {...(question.choices.length > 0
        ? { choices: question.choices, onChoose: (id: string) => void answerChoice(question.id, id) }
        : {})}
      {...(actions.length > 0
        ? {
            actions,
            onAction: (id: string) =>
              void (id === SHOW_ACTION
                ? target && showItem(question.id, target)
                : answerAction(question.id, id, selected)),
          }
        : {})}
      pending={pending}
      onClose={() => void closeSurface("question").catch(say)}
    />
  );
}

type MeetingPhase = Extract<PillView["phase"], { kind: "meeting" }>;

/** Carte de « Répondre en réunion » (AP-13) : la question repérée, la réponse préparée, « Dire » et « Annuler ». */
function MeetingCard({ phase, onAction }: { phase: MeetingPhase; onAction: (id: string) => void }) {
  const p = useT().pill;
  const ready = phase.stage === "ready";
  return (
    <FloatingCard
      name={p.name}
      hasFace={false}
      context={p.meeting.context}
      question={phase.question ?? ""}
      body={phase.answer ?? ""}
      bodyLabel={p.meeting.answerLabel}
      {...(ready
        ? {
            actions: [
              { id: MEETING_SAY, label: p.meeting.say, isPrimary: true },
              { id: MEETING_CANCEL, label: p.meeting.cancel },
            ],
            onAction,
          }
        : {})}
      onClose={() => onAction(CLOSE)}
    />
  );
}

/** La carte de « Répondre en réunion » se montre dès que la réponse est prête, et reste pendant la voix. */
function meetingCard(view: PillView): MeetingPhase | null {
  const phase = view.phase;
  if (phase.kind !== "meeting" || !phase.answer) return null;
  return phase.stage === "ready" || phase.stage === "speaking" ? phase : null;
}

type ReportPhase = Extract<PillView["phase"], { kind: "report" }>;

/**
 * Résultat d’un travail fini hors de la pastille : il reste jusqu’à « Fermer ». Alfred le porte, et nomme l’agent qui
 * le lui a donné (AP-51, AP-56). Court et sans titre, le résultat est le titre.
 */
function ReportCard({
  report,
  pending,
  onAction,
}: {
  report: ReportPhase;
  pending: number;
  onAction: (id: string) => void;
}) {
  const p = useT().pill;
  const alone = !report.title && fitsPill(report.text);
  return (
    <FloatingCard
      name={p.name}
      hasFace={false}
      {...(report.agent ? { context: report.agent.name } : {})}
      question={alone ? report.text : (report.title ?? p.card.report)}
      {...(report.failed
        ? { content: <FailureText cause={report.text} label={p.card.failure} /> }
        : report.text && !alone
          ? cardText(report.text)
          : {})}
      actions={[{ id: OPEN, label: p.open, icon: <ArrowUpRight aria-hidden="true" /> }]}
      onAction={onAction}
      pending={pending}
      onClose={() => onAction(CLOSE)}
    />
  );
}

type Labels = ReturnType<typeof useT>["pill"];

/** Titre d’un message qui passe en carte : la panne se nomme, une réponse rappelle la demande. */
function messageTitle(view: PillView, broken: boolean, p: Labels): string {
  if (broken || view.phase.kind === "failed" || view.phase.kind === "meeting") return p.card.failed;
  if (view.phase.kind === "report") return p.card.report;
  return view.asked ?? p.card.answer;
}

/** La barre d’Alfred : ce qu’on lui dit, et sa réflexion. Rien d’autre ne s’y écrit. */
function barState(
  view: PillView,
  extra: { levels: number[]; text: string; setText: (text: string) => void },
  p: Labels,
): FloatingPillState {
  const idle: FloatingPillState = { kind: "idle", message: p.idle };
  const phase = view.phase;
  // Le micro met un instant à donner son premier niveau : d’ici là, les barres ondulent au lieu de rester figées (AP-70).
  const flow = extra.levels.length > 0 ? { levels: extra.levels } : {};
  const cancel = { id: MEETING_CANCEL, label: p.meeting.cancel, icon: <X aria-hidden="true" /> };
  const end = { id: END_LIVE, label: p.live.end, icon: <X aria-hidden="true" /> };
  switch (phase.kind) {
    case "listening":
      return {
        kind: "listening",
        ...flow,
        ...(view.handsFree
          ? {
              actions: [
                { id: SEND, label: p.send, icon: <ArrowUp aria-hidden="true" />, isPrimary: true },
                { id: WRITE, label: p.write, icon: <Keyboard aria-hidden="true" /> },
              ],
            }
          : {}),
      };
    case "typing":
      return {
        kind: "typing",
        value: extra.text,
        onChange: extra.setText,
        onSubmit: (value) => {
          extra.setText("");
          void submitText(value);
        },
        placeholder: phase.change ? p.changePlaceholder : p.typingPlaceholder,
        label: p.typingLabel,
      };
    case "thinking":
      // Alfred attend la réponse à sa question : il ne réfléchit plus (AP-39).
      return view.question ? idle : { kind: "thinking", label: view.plan ?? p.thinking };
    case "live": {
      // Conversation vocale continue (AP-12) : « Terminer » à chaque étape ; ce qu’Alfred dit se lit au-dessus.
      if (phase.stage === "listening") return { kind: "listening", ...flow, actions: [end] };
      if (phase.stage === "speaking") return { kind: "speaking", actions: [end] };
      return { kind: "thinking", label: view.plan ?? p.thinking, actions: [end] };
    }
    case "meeting":
      // Répondre en réunion (AP-13) : « Annuler » à chaque étape ; la carte porte la question et la réponse.
      if (phase.stage === "searching") return { kind: "thinking", label: p.meeting.searching, actions: [cancel] };
      if (phase.stage === "speaking") return { kind: "speaking", message: p.meeting.speaking, actions: [cancel] };
      return idle;
    default:
      return idle;
  }
}

/**
 * Les mots de l’utilisateur, au-dessus de la barre, qui garde sa taille pendant qu’il parle (AP-60). Ils restent tant
 * que la demande attend sa réponse (AP-91), sauf si une question prend leur place.
 */
function heardText(view: PillView, transcript: string, p: Labels): string {
  const phase = view.phase;
  if (phase.kind === "thinking" || phase.kind === "closed") return view.question ? "" : (view.sent?.text ?? "");
  if (phase.kind === "listening") return transcript;
  if (phase.kind !== "live" || phase.stage === "speaking") return "";
  return phase.stage === "listening" ? transcript || p.live.listening : (phase.text ?? "");
}

/** Un envoi attend l’accord : la demande se lit au-dessus de la barre, tant que l’utilisateur ne parle pas. */
function shownRequest(view: PillView, asked: PillQuestion): Message | null {
  const waits = view.phase.kind === "closed" && asked.items.some((item) => item.show?.action);
  return waits ? { message: asked.question } : null;
}

/** Ce qu’Alfred répond, au-dessus de la barre ; `null` : rien à dire, ou une carte le dit. */
function answerState(
  view: PillView,
  broken: string | null,
  isSpeaking: boolean,
  silence: string,
  p: Labels,
): Message | null {
  const close: FloatingAction = { id: CLOSE, label: p.close, icon: <X aria-hidden="true" /> };
  const open: FloatingAction = { id: OPEN, label: p.open, icon: <ArrowUpRight aria-hidden="true" /> };
  const quiet = (id: string): FloatingAction => ({
    id,
    label: silence,
    icon: <Square fill="currentColor" aria-hidden="true" />,
    isPrimary: true,
  });
  const say = (message: string, ...actions: FloatingAction[]): Message => ({ message, actions });
  if (broken) return say(broken, close);
  const phase = view.phase;
  switch (phase.kind) {
    case "reply":
    case "longReply":
      return say(phase.text, ...(isSpeaking ? [quiet(SILENCE)] : []), open, close);
    case "failed":
      return say(phase.message, ...(phase.conversation ? [open] : []), close);
    case "confirmed": {
      const undo = phase.undo;
      const done: Message = {
        isDone: true,
        message: phase.message ?? p.done,
        ...(undo ? { undo: { onUndo: () => void undoAction(undo.id), expiresAt: undo.expiresAt } } : {}),
      };
      return done;
    }
    case "live":
      if (phase.stage === "speaking" && phase.text) return say(phase.text, quiet(SILENCE_LIVE));
      // Pendant un appel, ou quand une autre application joue du son, la réponse se lit au lieu de se dire (AP-72).
      return phase.stage === "listening" && phase.text ? say(phase.text, close) : null;
    case "meeting": {
      if (phase.stage === "ready") return phase.message ? say(phase.message) : null;
      const done: Message = { isDone: true, message: p.meeting.done };
      if (phase.stage === "done") return done;
      if (phase.stage !== "failed") return null;
      return say(phase.message ?? p.meeting.failed, ...(phase.conversation ? [open] : []), close);
    }
    case "report":
      // Un résultat court et sans auteur se lit comme une réponse.
      return isPlainReport(phase) ? say(phase.text, open, close) : null;
    default:
      return null;
  }
}

const isPlainReport = (report: ReportPhase) =>
  !report.failed && !report.title && !report.agent && fitsPill(report.text);

/** Une commande refusée se dit dans la pastille. */
const say = (error: unknown) => usePill.setState({ error: errorMessage(error) });

/** « Arrêter » : un refus se dit, l’activité reste. */
async function halt(stop: Promise<{ stopped: boolean; message?: string | null }>, refused: string) {
  const { setNotice } = useActivities.getState();
  try {
    const answer = await stop;
    if (answer && (!answer.stopped || answer.message)) setNotice(answer.message || refused);
  } catch (error) {
    setNotice(errorMessage(error));
  }
}

export function PillWindow() {
  const t = useT();
  const p = t.pill;
  const view = usePill((state) => state.view);
  const error = usePill((state) => state.error);
  const levels = usePill((state) => state.levels);
  const transcript = usePill((state) => state.transcript);
  const speaking = usePill((state) => state.speaking);
  const muted = usePill((state) => state.muted);
  const activities = useActivities((state) => state.view);
  const roster = useActivities((state) => state.roster);
  const notice = useActivities((state) => state.notice);
  const [text, setText] = useState("");
  const chosen = useActivities((state) => state.chosen);
  const setChosen = useActivities((state) => state.choose);
  const root = useRef<HTMLDivElement>(null);
  const sent = useRef("");

  useEffect(() => usePill.getState().bind(), []);
  useEffect(() => useActivities.getState().bind(), []);

  // La fenêtre prend la taille du contenu : largeur du plus large bloc, hauteur de la colonne, marges comprises.
  useEffect(() => {
    const element = root.current;
    if (!element) return;
    const measure = () => {
      const blocks = Array.from(element.children);
      if (blocks.length === 0) return;
      const width = Math.max(...blocks.map((block) => block.getBoundingClientRect().width)) + 2 * MARGIN;
      const height = element.getBoundingClientRect().height;
      const size = `${Math.ceil(width)}x${Math.ceil(height)}`;
      if (size === sent.current) return;
      sent.current = size;
      void resizePill(Math.ceil(width), Math.ceil(height)).catch((error: unknown) => {
        // La fenêtre garde sa taille ; la prochaine mesure réessaie.
        sent.current = "";
        console.warn("Taille de la pastille non changée :", error);
      });
    };
    const sizes = new ResizeObserver(measure);
    // Un bloc arrive aussi sans rendu de cette fenêtre (activité, agents au travail) : chacun est suivi dès qu’il entre,
    // sinon son élargissement ne serait jamais mesuré et la fenêtre resterait étroite.
    const follow = () => {
      sizes.disconnect();
      sizes.observe(element);
      for (const block of Array.from(element.children)) sizes.observe(block);
      measure();
    };
    const blocks = new MutationObserver(follow);
    blocks.observe(element, { childList: true });
    follow();
    return () => {
      blocks.disconnect();
      sizes.disconnect();
    };
  }, []);

  // Prise hors d’un bouton ou d’un champ, la pastille suit la main : le cœur déplace sa fenêtre.
  useEffect(() => {
    const element = root.current;
    if (!element) return;
    let from: { x: number; y: number } | null = null;
    const press = (event: PointerEvent) => {
      // Le texte qui défile se sélectionne : il ne déplace pas la pastille.
      const onControl = (event.target as Element | null)?.closest(
        "button, a, input, textarea, [role=option], [role=group][tabindex]",
      );
      from = event.button === 0 && !onControl ? { x: event.screenX, y: event.screenY } : null;
    };
    const move = (event: PointerEvent) => {
      if (!from || Math.hypot(event.screenX - from.x, event.screenY - from.y) < DRAG_FROM) return;
      from = null;
      void dragPill().catch((error: unknown) => console.warn("Pastille non déplacée :", error));
    };
    const release = () => {
      from = null;
    };
    element.addEventListener("pointerdown", press);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", release);
    return () => {
      element.removeEventListener("pointerdown", press);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
    };
  }, []);

  const { agents, alfred, own } = teamOf(activities, roster, p.name);
  const isClosed = view.phase.kind === "closed" && !view.question && !view.sent && !error;
  const isOpen = !isClosed || view.hidden !== true || notice !== null;
  // Au repos, ce qu’Alfred fait en arrière-plan ne se montre que si le réglage le veut (AP-10). Ses agents, eux, sont
  // là dès que la barre est là (AP-98).
  const showsWork = isOpen && (activities.shown || !isClosed || notice !== null);
  // Barre masquée, ou Alfred sans travail à montrer : la pastille oublie le choix, ses tâches ne reviennent pas dépliées.
  const keepsChoice = chosen === ALFRED_AGENT ? showsWork : isOpen;
  useEffect(() => {
    if (!keepsChoice) setChosen(null);
  }, [keepsChoice, setChosen]);
  const meeting = meetingCard(view);
  // Pendant « Répondre en réunion », la question d’un agent attend derrière.
  const asked = view.phase.kind === "meeting" ? null : view.question;
  // Ses contenus sont au centre de l’écran (AP-90) : sa carte et ses boutons s’effacent, seule sa demande se lit ici.
  const isShown = asked !== null && view.preview?.question === asked.id;
  const question = isShown ? null : asked;
  // Une question passe devant le résultat, qui revient après la réponse : une seule carte à la fois.
  const report = view.phase.kind === "report" && !asked && !error ? view.phase : null;
  const broken = error ?? notice;
  const answer =
    asked && view.phase.kind === "report" && !broken
      ? null
      : (answerState(view, broken, speaking, t.voice.stopVoice, p) ?? (isShown ? shownRequest(view, asked) : null));
  const bar = barState(view, { levels, text, setText }, p);
  const heard = broken ? "" : heardText(view, transcript, p);
  const thinks = bar.kind === "thinking";
  const background = backgroundOf(showsWork ? own : [], { works: p.work.works(p.name), thinks, labels: p.activities });
  // L’anneau d’Alfred s’arrête dès qu’il a confié le travail : il attend, comme l’utilisateur (AP-58).
  const isWorking =
    thinks ||
    background?.kind === "working" ||
    (showsWork &&
      alfred.tasks.length > 0 &&
      own.every((activity) => activity.kind === "working") &&
      agents.every((agent) => agent.tasks.length === 0));
  const shown = chosen === ALFRED_AGENT ? alfred : agents.find((agent) => agent.id === chosen);

  /** « Fermer » d’un message : lui seul s’en va, la barre reste (AP-61). */
  const closeMessage = () => {
    if (error || notice) {
      if (error) usePill.setState({ error: null });
      else useActivities.getState().setNotice(null);
      void closeSurface("notice").catch((error: unknown) => console.warn("Barre non gardée :", error));
    } else if (view.phase.kind === "live") {
      void silenceLive().catch((error: unknown) => console.warn("Voix non coupée :", error));
    } else if (view.phase.kind === "meeting") {
      void closeSurface("notice")
        .then(() => cancelMeetingReply())
        .catch(say);
    } else void closeSurface("message").catch(say);
  };
  const onAction = (id: string) => {
    if (id === MEETING_SAY) void sayMeetingReply().catch(say);
    else if (id === MEETING_CANCEL) void cancelMeetingReply().catch(say);
    else if (id === SEND) void sendDictation().catch(say);
    else if (id === WRITE) void writeInstead().catch(say);
    else if (id === END_LIVE) void stopLive().catch(say);
    else if (id === SILENCE_LIVE) {
      void silenceLive().catch((error: unknown) => console.warn("Voix non coupée :", error));
    } else if (id === SILENCE) {
      usePill.setState({ speaking: false });
      void stopSpeaking().catch((error: unknown) => console.warn("Voix non coupée :", error));
    } else if (id === OPEN) {
      const conversation = "conversation" in view.phase ? view.phase.conversation : undefined;
      void openConversation(conversation);
    } else closeMessage();
  };
  const choose = (id: string) => setChosen(chosen === id ? null : id);
  const openTasks = () => {
    const task = shown?.tasks[0];
    if (shown && shown.id !== ALFRED_AGENT && shown.id !== WORKER_AGENT) void openAgent(shown.id).catch(say);
    else if (task?.activity) void openActivity(task.activity).catch(say);
    else void openConversation(task?.conversation).catch(say);
  };

  return (
    <FloatingWindow
      grows={view.below ? "down" : "up"}
      {...(view.width ? { width: view.width } : {})}
      {...(view.align ? { align: view.align } : {})}
      rootRef={root}
      data-test="pastille"
    >
      {meeting ? <MeetingCard phase={meeting} onAction={onAction} /> : null}
      {question ? <QuestionCard question={question} pending={view.pending} /> : null}
      {report && !isPlainReport(report) ? (
        <ReportCard report={report} pending={view.pending} onAction={onAction} />
      ) : null}
      {answer ? (
        <MessageSurface
          message={answer}
          title={messageTitle(view, broken !== null, p)}
          label={p.card.region}
          pending={question || meeting ? 0 : view.pending}
          onAction={onAction}
          onClose={closeMessage}
          onDismiss={escapePill}
        />
      ) : null}
      {heard ? (
        <FloatingAnswer
          name={p.typingLabel}
          message={heard}
          isLive
          {...(view.sent?.agent ? { target: { name: view.sent.agent } } : {})}
        />
      ) : null}
      {keepsChoice && shown ? (
        <AgentTasks
          agent={shown}
          onStop={(task) =>
            void halt(
              task.activity ? stopActivity(task.activity) : stopTask(task.conversation),
              p.activities.stopFailed,
            )
          }
          onOpen={openTasks}
          onClose={() => setChosen(null)}
        />
      ) : null}
      {/* Tous les agents, au-dessus de l’avatar d’Alfred (D-727, AP-98). */}
      <FloatingDock>
        {isOpen && agents.length > 0 ? <AgentFaces agents={agents} selectedId={chosen} onSelect={choose} /> : null}
        {isOpen ? (
          <FloatingPill
            name={p.name}
            state={{ ...ALFRED_FACE, ...bar }}
            isWorking={isWorking}
            {...(muted ? { muted: p.muted[muted] } : {})}
            {...(background
              ? {
                  background,
                  onBackgroundAction: () => void halt(stopActivity(background.id), p.activities.stopFailed),
                }
              : {})}
            {...(showsWork && alfred.tasks.length > 0
              ? { onFace: () => choose(ALFRED_AGENT), isFaceSelected: chosen === ALFRED_AGENT }
              : {})}
            onAction={onAction}
            onDismiss={escapePill}
          />
        ) : null}
      </FloatingDock>
    </FloatingWindow>
  );
}

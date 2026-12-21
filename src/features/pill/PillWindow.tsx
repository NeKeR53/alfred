/**
 * Fenêtre de la pastille (AP-2, AP-3, AP-50) : les agents en haut, puis la carte de la question en attente ou ce
 * qu’Alfred dit, écoute ou fait. Une seule largeur dans tous les états. La fenêtre suit la hauteur de son contenu, ancrée
 * par le bas ; l’utilisateur la prend n’importe où, hors d’un bouton ou d’un champ, et la pose où il veut. Tout vient de
 * socle-ui (`FloatingCard`, `FloatingPill`). Pendant la réflexion, l’étape du plan remplace « Alfred réfléchit… ».
 */
import { useEffect, useRef, useState } from "react";
import { FloatingCard, type FloatingCardItem, type FloatingPillState, formatShortcut, Stack, useSocle } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { soclePlatform } from "../../shell/socle";
import { AGENT_HUE, AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT } from "../roster/ids";
import { stopSpeaking } from "../voice/api";
import { ActivityPill } from "./ActivityPill";
import { useActivities } from "./activities";
import {
  answerAction,
  answerChoice,
  answerItem,
  cancelMeetingReply,
  dismissPill,
  dragPill,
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
import { ALFRED_FACE, cardText, fitsPill, MessageSurface } from "./MessageSurface";
import { usePill } from "./store";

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

/** Avatar de celui qui parle, par le nom que le cœur donne : le même qu’à l’étage des agents. */
function useFace(name: string) {
  const alfred = useT().pill.name;
  const agent = useActivities((state) => state.roster.find((known) => known.name === name));
  if (name === alfred || agent?.id === ALFRED_AGENT) return ALFRED_FACE;
  if (!agent) return {};
  return { icon: <AgentIcon id={agent.id} icon={agent.icon} size={14} />, hue: AGENT_HUE };
}

function QuestionCard({ question, pending }: { question: PillQuestion; pending: number }) {
  const p = useT().pill;
  const selected = usePill((state) => (state.selected?.question === question.id ? state.selected.item : null));
  const select = usePill((state) => state.select);
  const face = useFace(question.agent);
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
        name={question.agent}
        {...face}
        context={question.agent === p.name ? p.approval.context : `${question.agent} · ${p.approval.context}`}
        question={question.question}
        actions={[...options, { id: "__see", label: p.approval.see }]}
        onAction={(id) =>
          void (id === "__see" ? openConversation(question.conversation) : answerAction(question.id, id))
        }
        voiceHint={p.approval.hint}
        pending={pending}
        onClose={() => void dismissPill()}
      />
    );
  }
  // L’avatar dit qui parle ; un autre agent qu’Alfred se nomme aussi.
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
      name={question.agent}
      {...face}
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
      onClose={() => void dismissPill()}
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
      {...ALFRED_FACE}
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
      onClose={() => onAction(MEETING_CANCEL)}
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
 * Compte rendu d’un travail fini hors de la pastille : la carte paraît seule, et reste jusqu’à « Fermer ». Alfred y parle
 * au nom de l’agent qui a la nouvelle (AP-51).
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
  const face = useFace(report.agent?.name ?? p.name);
  return (
    <FloatingCard
      name={report.agent?.name ?? p.name}
      {...face}
      context={report.agent ? `${report.agent.name} · ${p.card.reportContext}` : p.card.reportContext}
      question={report.title ?? p.card.report}
      {...(report.text ? cardText(report.text) : {})}
      actions={[{ id: "open", label: p.open, isPrimary: true }]}
      onAction={onAction}
      pending={pending}
      onClose={() => onAction("close")}
    />
  );
}

/** Titre d’un message qui passe en carte : la panne se nomme, une réponse rappelle la demande. */
function messageTitle(view: PillView, error: string | null, p: ReturnType<typeof useT>["pill"]): string {
  if (error || view.phase.kind === "failed" || view.phase.kind === "meeting") return p.card.failed;
  return view.asked ?? p.card.answer;
}

/** État de la pastille d’une ligne ; `null` : rien à montrer sous la carte. */
function pillState(
  view: PillView,
  error: string | null,
  extra: {
    levels: number[];
    transcript: string;
    text: string;
    setText: (text: string) => void;
    shortcut: string;
    /** Alfred dit sa réponse : « Arrêter la voix » (AP-11). */
    silence: { id: string; label: string } | null;
  },
  p: ReturnType<typeof useT>["pill"],
): FloatingPillState | null {
  if (error) return { kind: "ask", message: error, actions: [{ id: "close", label: p.close }] };
  const phase = view.phase;
  switch (phase.kind) {
    case "closed":
    case "report":
      return null;
    case "listening":
      return {
        kind: "listening",
        levels: extra.levels,
        transcript: extra.transcript,
        placeholder: p.listening,
        ...(extra.shortcut ? { shortcut: extra.shortcut } : {}),
        ...(view.handsFree
          ? {
              actions: [
                { id: SEND, label: p.send },
                { id: WRITE, label: p.write },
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
      return { kind: "thinking", label: view.plan ?? p.thinking };
    case "live": {
      // Conversation vocale continue (AP-12) : « Terminer » à chaque étape ; la voix se coupe sans finir.
      const end = { id: END_LIVE, label: p.live.end };
      if (phase.stage === "listening")
        return {
          kind: "listening",
          levels: extra.levels,
          transcript: extra.transcript,
          placeholder: p.live.listening,
          actions: [end],
        };
      if (phase.stage === "thinking") {
        const heard = phase.text && fitsPill(phase.text) ? phase.text : p.thinking;
        return { kind: "thinking", label: view.plan ?? heard, actions: [end] };
      }
      return {
        kind: "speaking",
        ...(phase.text ? { message: phase.text } : {}),
        actions: [{ id: SILENCE_LIVE, label: p.live.stopVoice }, end],
      };
    }
    case "meeting": {
      // Répondre en réunion (AP-13) : « Annuler » à chaque étape ; la carte porte la question et la réponse.
      const cancel = { id: MEETING_CANCEL, label: p.meeting.cancel };
      if (phase.stage === "searching") return { kind: "thinking", label: p.meeting.searching, actions: [cancel] };
      if (phase.stage === "ready") return phase.message ? { kind: "ask", message: phase.message, actions: [] } : null;
      if (phase.stage === "speaking") return { kind: "speaking", message: p.meeting.speaking, actions: [cancel] };
      if (phase.stage === "done") return { kind: "done", message: p.meeting.done };
      return {
        kind: "ask",
        message: phase.message ?? p.meeting.failed,
        actions: [
          ...(phase.conversation ? [{ id: "open", label: p.open }] : []),
          { id: MEETING_CANCEL, label: p.close },
        ],
      };
    }
    case "reply":
      return extra.silence
        ? { kind: "ask", message: phase.text, actions: [extra.silence] }
        : { kind: "done", message: phase.text };
    case "longReply":
      return {
        kind: "ask",
        message: phase.text,
        actions: [
          { id: "open", label: p.open, isPrimary: true },
          ...(extra.silence ? [extra.silence] : []),
          { id: "close", label: p.close },
        ],
      };
    case "failed":
      return {
        kind: "ask",
        message: phase.message,
        actions: [...(phase.conversation ? [{ id: "open", label: p.open }] : []), { id: "close", label: p.close }],
      };
    case "confirmed": {
      const undo = phase.undo;
      return {
        kind: "done",
        message: phase.message ?? p.done,
        ...(undo ? { undo: { onUndo: () => void undoAction(undo.id), expiresAt: undo.expiresAt } } : {}),
      };
    }
  }
}

export function PillWindow() {
  const t = useT();
  const p = t.pill;
  const { messages: names } = useSocle();
  const view = usePill((state) => state.view);
  const error = usePill((state) => state.error);
  const levels = usePill((state) => state.levels);
  const transcript = usePill((state) => state.transcript);
  const speaking = usePill((state) => state.speaking);
  const [text, setText] = useState("");
  const root = useRef<HTMLElement>(null);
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

  const shortcut = view.shortcut ? formatShortcut(view.shortcut, soclePlatform() === "macos", names) : "";
  const silence = speaking ? { id: SILENCE, label: t.voice.stopVoice } : null;
  const meeting = meetingCard(view);
  // Pendant « Répondre en réunion », la question d’un agent attend derrière.
  const question = view.phase.kind === "meeting" ? null : view.question;
  // Alfred attend la réponse : « Alfred réfléchit… » sous la question ne dirait rien et prendrait de la hauteur (AP-39).
  const waits = question !== null && view.phase.kind === "thinking" && !error;
  const state = waits ? null : pillState(view, error, { levels, transcript, text, setText, shortcut, silence }, p);
  const onAction = (id: string) => {
    if (id === MEETING_SAY) {
      void sayMeetingReply().catch((error: unknown) => usePill.setState({ error: errorMessage(error) }));
    } else if (id === MEETING_CANCEL) {
      void cancelMeetingReply().catch((error: unknown) => usePill.setState({ error: errorMessage(error) }));
    } else if (id === SEND) {
      void sendDictation().catch((error: unknown) => usePill.setState({ error: errorMessage(error) }));
    } else if (id === WRITE) {
      void writeInstead().catch((error: unknown) => usePill.setState({ error: errorMessage(error) }));
    } else if (id === END_LIVE) {
      void stopLive().catch((error: unknown) => usePill.setState({ error: errorMessage(error) }));
    } else if (id === SILENCE_LIVE) {
      void silenceLive().catch((error: unknown) => console.warn("Voix non coupée :", error));
    } else if (id === SILENCE) {
      usePill.setState({ speaking: false });
      void stopSpeaking().catch((error: unknown) => console.warn("Voix non coupée :", error));
    } else if (id === "open") {
      const phase = view.phase;
      const conversation =
        phase.kind === "longReply" || phase.kind === "report" || phase.kind === "failed" || phase.kind === "meeting"
          ? (phase.conversation ?? undefined)
          : undefined;
      void openConversation(conversation);
    } else void dismissPill();
  };

  // Une question passe devant le compte rendu, qui revient après la réponse : une seule carte à la fois.
  const report = view.phase.kind === "report" && !question && !error ? view.phase : null;
  const idle = !question && !meeting && !report && !state;

  return (
    <Stack rootRef={root} align="center" justify="end" gap={8} padding={MARGIN} data-test="pastille">
      {/* Ce qui tourne reste visible pendant un échange, en haut (AP-39) ; la clé oublie le choix d’un échange à l’autre. */}
      <ActivityPill key={idle ? "idle" : "busy"} busy={!idle} />
      {meeting ? <MeetingCard phase={meeting} onAction={onAction} /> : null}
      {question ? <QuestionCard question={question} pending={view.pending} /> : null}
      {report ? <ReportCard report={report} pending={view.pending} onAction={onAction} /> : null}
      {state ? (
        <MessageSurface
          state={state}
          title={messageTitle(view, error, p)}
          pending={question || meeting ? 0 : view.pending}
          onAction={onAction}
          onDismiss={() => void (view.phase.kind === "meeting" ? cancelMeetingReply() : dismissPill())}
        />
      ) : null}
    </Stack>
  );
}

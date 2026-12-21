/**
 * Fenêtre de la pastille (AP-2, AP-3) : la carte de la question en attente, au-dessus de la pastille d’une ligne
 * (écoute, saisie, réflexion, réponse). La fenêtre suit la taille de son contenu : le cœur la pose en bas au centre de
 * l’écran actif, ancrée par le bas. Tout vient de socle-ui (`FloatingCard`, `FloatingPill`) ; un texte qui ne tient pas
 * sur une ligne passe en carte (`MessageSurface`). Pendant la réflexion, l’étape du plan remplace « Alfred réfléchit… ».
 */
import { useEffect, useRef, useState } from "react";
import { FloatingCard, type FloatingCardItem, type FloatingPillState, formatShortcut, Stack, useSocle } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { soclePlatform } from "../../shell/socle";
import { stopSpeaking } from "../voice/api";
import { ActivityPill } from "./ActivityPill";
import { useActivities } from "./activities";
import { useWorkingAgents } from "./agents";
import {
  answerAction,
  answerChoice,
  answerItem,
  cancelMeetingReply,
  dismissPill,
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
import { cardBody, fitsLine, MessageSurface } from "./MessageSurface";
import { usePill } from "./store";

/** Action « Arrêter la voix » de la pastille (AP-11). */
const SILENCE = "silence";
/** Action « Terminer » de la conversation vocale continue (AP-12). */
const END_LIVE = "endLive";
/** « Envoyer » pendant la dictée mains libres (AP-34). */
const SEND = "send";
/** « Écrire » pendant la dictée mains libres : le micro se ferme, la saisie s’ouvre (AP-40). */
const WRITE = "write";
/** « Arrêter la voix » pendant la conversation vocale : la pastille réécoute (AP-12). */
const SILENCE_LIVE = "silenceLive";

/** « Dire » et « Annuler » de « Répondre en réunion » (AP-13). */
const MEETING_SAY = "meetingSay";
const MEETING_CANCEL = "meetingCancel";

/** Le micro ou le clavier sert à l’utilisateur : l’écoute de la réunion laisse la place. */
const TALKING: ReadonlySet<PillView["phase"]["kind"]> = new Set(["listening", "live", "typing", "meeting"]);

/** Marge autour du contenu : la surface et son contour de focus restent dans la fenêtre. */
const MARGIN = 16;

/** L’élément que « Montre-moi » ouvrirait : celui choisi, ou le seul qui a un contenu. */
export function showTarget(question: PillQuestion, selected: string | null): string | null {
  const shown = question.items.filter((item) => item.show);
  if (selected) return shown.some((item) => item.id === selected) ? selected : null;
  return shown.length === 1 ? (shown[0]?.id ?? null) : null;
}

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
        name={question.agent}
        context={p.approval.context}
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
      {...(question.context ? { context: question.context } : {})}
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
      voiceHint={false}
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

/** Compte rendu d’un travail fini hors de la pastille : la carte paraît seule, et reste jusqu’à « Fermer ». */
function ReportCard({ text, pending, onAction }: { text: string; pending: number; onAction: (id: string) => void }) {
  const p = useT().pill;
  return (
    <FloatingCard
      name={p.name}
      context={p.card.reportContext}
      question={p.card.report}
      body={cardBody(text)}
      actions={[{ id: "open", label: p.open, isPrimary: true }]}
      onAction={onAction}
      voiceHint={false}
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
        return { kind: "listening", levels: extra.levels, placeholder: p.live.listening, actions: [end] };
      if (phase.stage === "thinking") {
        const heard = phase.text && fitsLine(phase.text) ? phase.text : p.thinking;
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
        message: p.longReply,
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
  const agents = useWorkingAgents();
  const [text, setText] = useState("");
  const root = useRef<HTMLElement>(null);
  const sent = useRef("");

  useEffect(() => usePill.getState().bind(), []);
  // Les activités se suivent ici, pas dans `ActivityPill` : les agents au travail se montrent aussi pendant la réflexion.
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
  const thinking = view.phase.kind === "thinking" || view.phase.kind === "live";
  const idle = !question && !meeting && !report && !state;
  const talking = TALKING.has(view.phase.kind);

  return (
    <Stack rootRef={root} align="center" justify="end" gap={8} padding={MARGIN} data-test="pastille">
      {meeting ? <MeetingCard phase={meeting} onAction={onAction} /> : null}
      {question ? <QuestionCard question={question} pending={view.pending} /> : null}
      {report ? <ReportCard text={report.text} pending={view.pending} onAction={onAction} /> : null}
      {state ? (
        <MessageSurface
          state={state}
          {...(thinking ? { agents } : {})}
          title={messageTitle(view, error, p)}
          pending={question || meeting ? 0 : view.pending}
          onAction={onAction}
          onDismiss={() => void (view.phase.kind === "meeting" ? cancelMeetingReply() : dismissPill())}
        />
      ) : null}
      {/* Activités en arrière-plan (AP-10) : quand rien ne passe devant. L’écoute d’une réunion, elle, reste sous la
          réflexion, la réponse ou la question : sans elle, un micro ouvert ne se verrait plus. */}
      {idle || !talking ? <ActivityPill listeningOnly={!idle} /> : null}
    </Stack>
  );
}

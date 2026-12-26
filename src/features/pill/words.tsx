/**
 * Ce que la pastille montre, d’après l’état du cœur (AP-103) : un seul état de `Companion` (socle-ui) à la fois. L’ordre
 * dit la priorité : ce que l’utilisateur fait, le geste qu’il vient de déclencher, ce qu’Alfred a à dire ou demande, puis
 * ce qu’il fait (survol) et ses agents. Rien de tout cela : `rest`, il ne reste que l’icône. Une nouvelle ou une question
 * se dit en une phrase ; sa carte est dans la pile (`cards.tsx`, AP-130).
 */
import { ArrowUp, ArrowUpRight, Keyboard, Mail, Square, X } from "lucide-react";
import type { CompanionAgent, CompanionSheet, CompanionState, CompanionTool } from "socle-ui";
import type { AlfredMessages } from "../../i18n";
import { AgentIcon } from "../roster/agentIcon";
import type { PillPhase, PillView } from "./api";
import { FormattedText } from "./FormattedText";
import { type PillAgent, type PillTeam, WORKER_AGENT } from "./team";

/** Ce que fait un bouton de la pastille. */
export const TOOL = {
  open: "open",
  close: "close",
  /** « Arrêter la voix » (AP-11). */
  silence: "silence",
  /** La même, pendant la conversation vocale : la pastille réécoute (AP-12). */
  silenceLive: "silenceLive",
  /** « Terminer » la conversation vocale. */
  endLive: "endLive",
  /** « Envoyer » et « Écrire » pendant la dictée mains libres (AP-34, AP-41). */
  send: "send",
  write: "write",
  /** « Dire » et « Annuler » de « Répondre en réunion » (AP-13). */
  meetingSay: "meetingSay",
  meetingCancel: "meetingCancel",
  /** Un travail en cours. */
  stop: "stop",
} as const;

/** L’élément d’une saisie qui attend le nom d’une voix (`pill/voices.rs`, `TYPED`). */
export const VOICE_NAME = "__name";

/** Préfixe d’un travail d’Alfred dans la ligne des agents : la suite est son activité. */
export const OWN_WORK = "activity:";

/** Une phrase de la pastille, au plus ; le texte entier se lit dans la bulle. */
const MAX_LINE = 90;

type Labels = AlfredMessages["pill"];

export interface Said {
  view: PillView;
  error: string | null;
  transcript: string;
  level?: number;
  speaking: boolean;
  /** Pourquoi Alfred se tait, en mots. */
  hush: string | null;
  sheet: { question: string; sheet: CompanionSheet } | null;
  team: PillTeam;
  text: string;
  labels: Labels;
  stopVoice: string;
  on: {
    type: (text: string) => void;
    submit: (text: string) => void;
    undo: (id: string) => void;
    /** Ouvre en entier ce qui se dit en une ligne. */
    read: () => void;
    tool: (id: string) => void;
    /** Un clic sur un agent : sa carte. */
    agent: (id: string) => void;
    /** Un double clic : sa conversation, dans l’application. */
    openAgent: (id: string) => void;
    stop: (id: string) => void;
    /** Clic sur ce qu’Alfred dit au survol : comme sur l’icône. */
    press: () => void;
  };
}

const icon = {
  open: <ArrowUpRight aria-hidden="true" />,
  close: <X aria-hidden="true" />,
  stop: <Square fill="currentColor" aria-hidden="true" />,
};

/** La première ligne d’un texte, sans sa mise en forme ; coupée entre deux mots, « … » le dit. */
export function headline(text: string): string {
  const line =
    text
      .split("\n")
      .map((one) =>
        one
          .replace(/^[\s#>*+-]+/, "")
          .replace(/\*\*|__|`/g, "")
          .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
          .trim(),
      )
      .find(Boolean) ?? "";
  if ([...line].length <= MAX_LINE) return line;
  const cut = [...line].slice(0, MAX_LINE).join("");
  return `${cut.slice(0, Math.max(cut.lastIndexOf(" "), 1)).trimEnd()}…`;
}

/** Tient sur une ligne, sans contenu dessous. */
export const isShort = (text: string) => !text.trim().includes("\n") && [...text.trim()].length <= MAX_LINE;

/** L’objet, avec le timbre du service pour une lettre. */
const stamped = (sheet: CompanionSheet): CompanionSheet =>
  sheet.kind === "send" ? { ...sheet, icon: <Mail aria-hidden="true" /> } : sheet;

/** Répondre en réunion (AP-13) : « Annuler » à chaque étape ; la bulle porte la question et la réponse. */
function meets(phase: Extract<PillPhase, { kind: "meeting" }>, { labels: p, on }: Said): CompanionState {
  const cancel: CompanionTool = { id: TOOL.meetingCancel, label: p.meeting.cancel, icon: icon.close };
  if (phase.answer && (phase.stage === "ready" || phase.stage === "speaking")) {
    const speaks = phase.stage === "speaking";
    return {
      kind: "asking",
      id: "meeting",
      lead: phase.message ?? (speaks ? p.meeting.speaking : p.meeting.context),
      ...(phase.question ? { question: phase.question } : {}),
      content: <FormattedText text={phase.answer} />,
      answers: [
        ...(speaks ? [] : [{ id: TOOL.meetingSay, label: p.meeting.say, isPrimary: true }]),
        { id: TOOL.meetingCancel, label: p.meeting.cancel },
      ],
      onAnswer: on.tool,
    };
  }
  if (phase.stage === "done") return { kind: "saying", id: "meeting:done", text: p.meeting.done };
  if (phase.stage === "failed")
    return {
      kind: "saying",
      id: "meeting:failed",
      text: phase.message ?? p.meeting.failed,
      tools: [
        ...(phase.conversation ? [{ id: TOOL.open, label: p.open, icon: icon.open }] : []),
        { id: TOOL.close, label: p.close, icon: icon.close },
      ],
    };
  return { kind: "saying", id: "meeting:searching", text: p.meeting.searching, tools: [cancel] };
}

/** Conversation vocale continue (AP-12) : « Terminer » à chaque étape. */
function converses(phase: Extract<PillPhase, { kind: "live" }>, said: Said): CompanionState {
  const { view, transcript, level, labels: p, stopVoice } = said;
  const end: CompanionTool = { id: TOOL.endLive, label: p.live.end, icon: icon.close };
  if (phase.stage === "speaking") {
    const quiet = { id: TOOL.silenceLive, label: stopVoice, icon: icon.stop };
    return { kind: "saying", id: "live:speaking", text: phase.text ?? "", tools: [quiet, end] };
  }
  if (phase.stage === "thinking")
    return {
      kind: "saying",
      id: "live:thinking",
      // Tant qu’Alfred n’a pas pris la demande, ses mots restent : rien ne dit qu’il réfléchit (AP-120).
      text: view.plan ?? phase.text ?? (view.thinks ? p.thinking : transcript || p.live.listening),
      tools: [end],
    };
  // Pendant un appel, ou quand une autre application joue du son, la réponse se lit au lieu de se dire (AP-72).
  if (phase.text && !transcript)
    return {
      kind: "saying",
      id: "live:unsaid",
      text: phase.text,
      tools: [{ id: TOOL.silenceLive, label: p.close, icon: icon.close }, end],
    };
  return {
    kind: "listening",
    text: transcript,
    placeholder: p.live.listening,
    ...(level === undefined ? {} : { level }),
    tools: [end],
  };
}

/** Un résultat, une nouvelle ou une panne : une phrase. Un clic ouvre la pile sur sa carte. */
function tells(phase: Extract<PillPhase, { kind: "report" | "failed" }>, { labels: p, stopVoice, speaking, on }: Said): CompanionState {
  if (phase.kind === "failed")
    return {
      kind: "saying",
      id: `failed:${phase.message}`,
      text: headline(phase.message),
      isNew: true,
      onPress: on.read,
    };
  const { id, agent, subject, title, failed, text, say: phrase } = phase;
  return {
    kind: "saying",
    id,
    // Le sujet prend la place du nom de l’agent (AP-143).
    // La phrase de la barre est celle que la voix dit (AP-145).
    ...saidBy(subject ?? agent?.name, phrase ?? title ?? (failed ? p.failedWork : headline(text))),
    isNew: true,
    onPress: on.read,
    ...(speaking ? { tools: [{ id: TOOL.silence, label: stopVoice, icon: icon.stop }] } : {}),
  };
}

/** Le texte à la suite du nom de l’agent, déjà écrit devant : le nom ne s’y répète pas. */
export function afterName(name: string, text: string): string {
  if (!name || !text.toLowerCase().startsWith(name.toLowerCase())) return text;
  const rest = text.slice(name.length);
  // « Mailsoft » ou « Mails-pro » ne sont pas « Mails ».
  return /^[\p{L}\p{N}_’'-]/u.test(rest) ? text : rest.replace(/^[\s,:;.!–—-]+/u, "");
}

/** Alfred ne se nomme pas quand il parle. */
const byOther = (name: string, p: Labels) => (name === p.name ? undefined : name);

/** Une phrase et l’agent qui la dit, nommé une seule fois. */
function saidBy(by: string | undefined, text: string): { text: string; by?: string } {
  const rest = by ? afterName(by, text) : text;
  return by && rest ? { text: rest, by } : { text };
}

/** Ce que fait un agent, à la suite de son nom. Au repos, rien : son nom suffit. */
export function doingOf({ name, failed, tasks }: PillAgent, p: Labels): string {
  const [task, ...others] = tasks;
  if (!task) return failed ? p.agents.failed : "";
  if (others.length > 0) return p.agents.tasks(tasks.length);
  // Sans plan, l’étape dit seulement qu’il travaille ; un nom trop long y devient « Alfred » (`stepOf`).
  const step = [p.work.works(name), p.work.works("Alfred")].includes(task.step) ? "" : task.step;
  return afterName(name, headline(step || task.title)) || p.agents.works;
}

/** Les agents tels que la pastille les montre : sa ligne ouverte, ou toujours là quand Alfred vit dans la barre. */
export function agentsOf({ agents, own }: PillTeam, p: Labels, sentTo?: string): CompanionAgent[] {
  const stop: CompanionTool = { id: TOOL.stop, label: p.activities.stop, icon: icon.stop };
  return [
    ...agents.map((agent) => ({
      id: agent.id,
      name: agent.name,
      doing: doingOf(agent, p),
      // Celui qui vient de recevoir la demande tourne tout de suite, sans attendre sa première étape (AP-120).
      isWorking: agent.tasks.length > 0 || agent.name === sentTo,
      isFailed: agent.failed === true,
      icon: <AgentIcon id={agent.id} {...(agent.icon ? { icon: agent.icon } : {})} size={14} />,
      // Logo ou couleur de l’agent (D-722) : socle-ui les dessine dans l’avatar.
      ...(agent.iconUrl ? { logo: agent.iconUrl } : {}),
      ...(agent.hue ? { hue: agent.hue } : {}),
      ...(agent.tasks.length > 0 ? { tool: stop } : {}),
    })),
    // Ce qu’Alfred fait lui-même en arrière-plan (écouter une réunion) s’arrête ici aussi.
    ...own
      .filter((activity) => activity.kind !== "working")
      .map((activity) => ({
        id: `${OWN_WORK}${activity.id}`,
        name: activity.label,
        doing: activity.detail ?? "",
        isWorking: true,
        icon: <AgentIcon id="" icon={activity.kind === "listening" ? "mic" : "search"} size={14} />,
        tool: stop,
      })),
  ];
}

/** La ligne des agents. Sous la pile, elle porte aussi le compte. */
function rowOf({ view, team, labels: p, on }: Said): CompanionState {
  const agents = agentsOf(team, p, view.sent?.agent);
  // Sans aucun agent, la ligne serait vide : Alfred dit comment lui parler.
  if (agents.length === 0 && !view.stack) return { kind: "saying", id: "alone", text: p.idle };
  return { kind: "agents", agents, onAgent: on.agent, onAgentOpen: on.openAgent, onAgentTool: on.stop };
}

/** Au survol, Alfred dit ce qu’il a à dire, sinon ce qu’il fait, sinon pourquoi il se tait. */
function hovers({ view, team, hush, labels: p, on }: Said): CompanionState {
  const say = (text: string, by?: string): CompanionState => ({
    kind: "saying",
    id: "hover",
    ...saidBy(by, text),
    onPress: on.press,
  });
  const [first] = view.cards;
  if (first?.card === "question") return say(first.question.question, byOther(first.question.agent, p));
  if (first) return say(first.say ?? first.title ?? headline(first.text), first.subject ?? first.agent?.name);
  if (view.thinks && view.phase.kind === "thinking") return say(view.plan ?? p.thinking);
  const busy = team.agents.filter((agent) => agent.tasks.length > 0);
  const [only] = busy;
  if (only && busy.length === 1) return say(doingOf(only, p), only.name);
  if (busy.length > 1) return say(p.agents.working(busy.map((agent) => agent.name).join(", ")));
  const [main] = team.own;
  if (main) return say(main.detail ? `${main.label} · ${main.detail}` : main.label);
  if (view.sent?.agent) return say(p.handles, view.sent.agent);
  const [task] = team.alfred.tasks;
  if (task) return say(headline(task.step || task.title) || p.thinking);
  return say(hush ?? p.idle);
}

/** Ce qu’attend la saisie : un message, une correction, ou le nom d’une voix de la réunion. */
function hintOf(change: string | undefined, p: Labels): string {
  if (change === undefined) return p.typingPlaceholder;
  return change === VOICE_NAME ? p.namePlaceholder : p.changePlaceholder;
}

/** L’état à montrer. */
export function wordsOf(said: Said): CompanionState {
  const { view, error, transcript, level, speaking, sheet, text, labels: p, stopVoice, on } = said;
  const { phase, question, done } = view;
  const close: CompanionTool = { id: TOOL.close, label: p.close, icon: icon.close };
  const gesture = (id: string) => (sheet?.question === id ? { gesture: { id, sheet: stamped(sheet.sheet) } } : {});
  if (error) return { kind: "saying", id: `error:${error}`, text: error, tools: [close] };
  switch (phase.kind) {
    case "listening":
      return {
        kind: "listening",
        text: transcript,
        placeholder: p.listening,
        ...(level === undefined ? {} : { level }),
        ...(view.handsFree
          ? {
              tools: [
                { id: TOOL.send, label: p.send, icon: <ArrowUp aria-hidden="true" /> },
                { id: TOOL.write, label: p.write, icon: <Keyboard aria-hidden="true" /> },
              ],
            }
          : {}),
      };
    case "typing":
      return {
        kind: "typing",
        value: text,
        onChange: on.type,
        onSubmit: on.submit,
        placeholder: hintOf(phase.change?.[1], p),
        label: phase.change?.[1] === VOICE_NAME ? p.namePlaceholder : p.typingLabel,
      };
    case "live":
      return converses(phase, said);
    case "meeting":
      return meets(phase, said);
    case "confirmed": {
      const { undo } = phase;
      return {
        kind: "saying",
        id: undo?.id ?? "confirmed",
        text: phase.message ?? p.done,
        ...(undo
          ? {
              ...(undo.waits || view.stack ? {} : gesture(undo.id)),
              undo: { onUndo: () => on.undo(undo.id), expiresAt: undo.expiresAt },
            }
          : {}),
      };
    }
    default:
  }
  // La réponse arrive avec le geste d’une action irréversible : elle le suit. Dans la pile ouverte, la carte dit déjà
  // « C’est noté » : seuls les mots de l’agent (« Envoyé à Paul ») se disent, sans geste.
  if (done && (!view.stack || done.text))
    return {
      kind: "saying",
      id: done.id,
      text: phase.kind === "reply" ? phase.text : (done.text ?? p.done),
      ...(view.stack ? {} : gesture(done.id)),
    };
  // Ses contenus sont au centre de l’écran (AP-90) : seule sa demande se lit ici.
  if (question && view.preview?.question === question.id)
    return { kind: "saying", id: question.id, text: question.question };
  // Une panne se dit avant la question qui revient : elle en est la raison.
  if (phase.kind === "report" || phase.kind === "failed") return tells(phase, said);
  // Dans la pile ouverte, sa carte est là.
  if (question && !view.stack)
    return {
      kind: "saying",
      id: question.id,
      ...saidBy(byOther(question.agent, p), question.question),
      isNew: true,
      onPress: on.read,
    };
  if (phase.kind === "reply")
    return {
      kind: "saying",
      id: `reply:${phase.text}`,
      ...saidBy(phase.subject, phase.text),
      tools: [
        ...(speaking ? [{ id: TOOL.silence, label: stopVoice, icon: icon.stop }] : []),
        ...(view.opened ? [{ id: TOOL.open, label: p.open, icon: icon.open }, close] : []),
      ],
      ...(view.opened ? {} : { onPress: on.read }),
    };
  if (view.hearing) return { kind: "saying", id: `hearing:${view.hearing}`, text: view.hearing };
  if (view.agents) return rowOf(said);
  if (view.sent && !view.sent.told && phase.kind === "closed")
    return view.sent.agent
      ? { kind: "saying", id: `sent:${view.sent.agent}`, by: view.sent.agent, text: p.handles }
      : { kind: "saying", id: "sent", text: p.entrusted };
  if (view.stack) return rowOf(said);
  if (view.hover) return hovers(said);
  return { kind: "rest" };
}

/**
 * L’anneau tourne autour de son visage, dans la pastille ouverte, tant qu’Alfred travaille lui-même, workers compris. Un
 * agent au travail a son propre anneau : celui d’Alfred ne tourne pas pour lui (AP-115).
 */
export function worksNow(view: PillView, { agents, alfred }: PillTeam): boolean {
  const { phase } = view;
  // Laya lit, ou un autre agent a la demande : Alfred ne réfléchit pas (AP-120).
  if (phase.kind === "thinking" || phase.kind === "live") return view.thinks === true;
  if (phase.kind === "meeting") return phase.stage === "searching";
  if (phase.kind !== "closed" || (view.question && !view.stack) || view.done) return false;
  const busy = alfred.tasks.length > 0 || agents.some((agent) => agent.id === WORKER_AGENT && agent.tasks.length > 0);
  return busy && (view.agents === true || view.hover === true || view.sent?.told === false);
}

/**
 * Ce que la pastille montre, d’après l’état du cœur (AP-103) : un seul état de `Companion` (socle-ui) à la fois. L’ordre
 * dit la priorité : ce que l’utilisateur fait, le geste qu’il vient de déclencher, ce qu’Alfred demande, ce qu’il a à
 * dire, puis ce qu’il fait (survol) et ses agents. Rien de tout cela : `rest`, il ne reste que l’icône.
 */
import { ArrowUp, ArrowUpRight, Keyboard, Mail, Square, X } from "lucide-react";
import type { CompanionAgent, CompanionAnswer, CompanionSheet, CompanionState, CompanionTool } from "socle-ui";
import type { AlfredMessages } from "../../i18n";
import { AgentIcon } from "../roster/agentIcon";
import type { PillPhase, PillQuestion, PillView } from "./api";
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

/** Réponses qu’Alfred ajoute à celles de l’agent. */
export const ANSWER = {
  approve: "__approve",
  later: "__later",
  change: "__change",
  see: "__see",
  show: "__show",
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
    show: (question: string, item: string) => void;
    item: (question: PillQuestion, id: string) => void;
    answer: (question: PillQuestion, id: string) => void;
    closeQuestion: () => void;
    tool: (id: string) => void;
    agent: (id: string) => void;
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

/** Tient dans la question d’une bulle, sans contenu dessous. */
const isShort = (text: string) => !text.trim().includes("\n") && [...text.trim()].length <= MAX_LINE;

/** L’objet, avec le timbre du service pour une lettre. */
const stamped = (sheet: CompanionSheet): CompanionSheet =>
  sheet.kind === "send" ? { ...sheet, icon: <Mail aria-hidden="true" /> } : sheet;

/** Le seul contenu, s’il propose une action et que l’agent n’a pas mis de boutons : Alfred met les siens. */
function proposalOf(question: PillQuestion) {
  const [item] = question.items;
  if (!item || question.items.length !== 1 || question.actions.length > 0) return null;
  const action = item.show && !item.show.image ? item.show.action : undefined;
  return action ? { item: item.id, label: action.label } : null;
}

function answersOf(question: PillQuestion, p: Labels): CompanionAnswer[] {
  if (question.approval) {
    const labels = { allow: p.approval.allow, allowAlways: p.approval.allowAlways, deny: p.approval.deny };
    // Trois réponses au plus : « Toujours ici » reste dans la conversation (Voir).
    return [
      ...question.approval.options
        .filter((option) => option.kind !== "allowAlways")
        .map((option) => ({ id: option.id, label: labels[option.kind], isPrimary: option.kind === "allow" })),
      { id: ANSWER.see, label: p.approval.see },
    ];
  }
  const proposal = proposalOf(question);
  if (proposal)
    return [
      { id: ANSWER.approve, label: proposal.label, isPrimary: true },
      { id: ANSWER.later, label: p.later },
      { id: ANSWER.change, label: p.other },
    ];
  // Rien que des contenus à lire : « Ouvrir » les montre en grand (AP-113).
  if (question.actions.length === 0 && question.items.length > 0 && question.items.every((item) => item.show))
    return [{ id: ANSWER.show, label: p.open, isPrimary: true }];
  return question.actions.map(({ id, label, primary }) => ({ id, label, isPrimary: primary === true }));
}

function asks(question: PillQuestion, { view, labels: p, on }: Said): CompanionState {
  const proposal = proposalOf(question);
  // Refusé : l’objet revient, et Alfred dit pourquoi.
  const refused = view.phase.kind === "failed" ? view.phase.message : null;
  const from = [question.agent === p.name ? "" : question.agent, question.context];
  const lead = refused ?? [...from, view.pending > 0 ? p.waiting(view.pending) : ""].filter(Boolean).join(" · ");
  const items = proposal
    ? []
    : question.items.length > 0
      ? question.items.map(({ id, title, detail, status }, index) => ({
          id,
          title,
          ...(detail ? { detail } : {}),
          ...(status ? { status: status.label } : {}),
          ...(question.items.length > 1 ? { number: index + 1 } : {}),
        }))
      : question.choices.map(({ id, label, description }) => ({
          id,
          title: label,
          ...(description ? { detail: description } : {}),
        }));
  const shown = question.items.filter((item) => item.show);
  const answers = answersOf(question, p);
  return {
    kind: "asking",
    id: question.id,
    ...(lead ? { lead } : {}),
    question: question.question,
    ...(question.sheet ? { sheet: stamped(question.sheet) } : {}),
    // Un clic sur la bulle ou sur l’objet n’ouvre rien : « Voir en grand » est une icône à part (AP-125).
    ...((question.sheet || proposal) && shown.length === 1 && shown[0]
      ? {
          onOpenSheet: (
            (item) => () =>
              on.show(question.id, item)
          )(shown[0].id),
        }
      : {}),
    ...(items.length > 0 ? { items, onItem: (id: string) => on.item(question, id) } : {}),
    ...(answers.length > 0 ? { answers, onAnswer: (id: string) => on.answer(question, id) } : {}),
    // « Plus tard » ferme déjà.
    ...(proposal ? {} : { onClose: on.closeQuestion }),
  };
}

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

/** Un résultat, une nouvelle ou une panne : une ligne ; ouvert, le texte entier dans la bulle. */
function tells(phase: Extract<PillPhase, { kind: "report" | "failed" }>, said: Said): CompanionState {
  const { view, labels: p, on } = said;
  const text = phase.kind === "report" ? phase.text : phase.message;
  const by = phase.kind === "report" ? phase.agent?.name : undefined;
  const failed = phase.kind === "failed" || phase.failed === true;
  const title = phase.kind === "report" ? phase.title : undefined;
  const id = `${phase.kind}:${by ?? ""}:${title ?? ""}:${text}`;
  if (!view.opened)
    return {
      kind: "saying",
      id,
      ...saidBy(by, title ?? (failed && phase.kind === "report" ? p.failedWork : headline(text))),
      isNew: true,
      // Un contenu à ouvrir reste là, avec « Ouvrir », jusqu’au geste de l’utilisateur (AP-116).
      ...(phase.kind === "report" && phase.content
        ? {
            tools: [
              { id: TOOL.open, label: p.open, icon: icon.open },
              { id: TOOL.close, label: p.close, icon: icon.close },
            ],
          }
        : {}),
      onPress: on.read,
    };
  const whole = !title && !failed && isShort(text);
  const question = whole ? headline(text) : (title ?? (failed ? p.failed : p.report));
  return {
    kind: "asking",
    id,
    ...(by && afterName(by, question) === question ? { lead: by } : {}),
    question,
    ...(whole || !text.trim() ? {} : { content: <FormattedText text={text} /> }),
    ...(phase.conversation ? { answers: [{ id: TOOL.open, label: p.open, isPrimary: true }], onAnswer: on.tool } : {}),
    onClose: () => on.tool(TOOL.close),
  };
}

/** Le texte à la suite du nom de l’agent, déjà écrit devant : le nom ne s’y répète pas. */
function afterName(name: string, text: string): string {
  if (!name || !text.toLowerCase().startsWith(name.toLowerCase())) return text;
  const rest = text.slice(name.length);
  // « Mailsoft » ou « Mails-pro » ne sont pas « Mails ».
  return /^[\p{L}\p{N}_’'-]/u.test(rest) ? text : rest.replace(/^[\s,:;.!–—-]+/u, "");
}

/** Une phrase et l’agent qui la dit, nommé une seule fois. */
function saidBy(by: string | undefined, text: string): { text: string; by?: string } {
  const rest = by ? afterName(by, text) : text;
  return by && rest ? { text: rest, by } : { text };
}

/** Ce que fait un agent, à la suite de son nom. Au repos, rien : son nom suffit. */
function doingOf({ name, failed, tasks }: PillAgent, p: Labels): string {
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

/** Au survol, Alfred dit ce qu’il a à dire, sinon ce qu’il fait, sinon pourquoi il se tait. */
function hovers({ view, team, hush, labels: p, on }: Said): CompanionState {
  const say = (text: string, by?: string): CompanionState => ({
    kind: "saying",
    id: "hover",
    ...saidBy(by, text),
    onPress: on.press,
  });
  const { news } = view;
  if (news?.kind === "report") return say(news.title ?? headline(news.text), news.agent?.name);
  if (news?.kind === "failed") return say(headline(news.message));
  const [asked] = view.waiting ?? [];
  if (asked) return say(asked.question);
  if (view.thinks && view.phase.kind === "thinking") return say(view.plan ?? p.thinking);
  const busy = team.agents.filter((agent) => agent.tasks.length > 0);
  const [first] = busy;
  if (first && busy.length === 1) return say(doingOf(first, p), first.name);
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
  const { view, error, transcript, level, speaking, sheet, team, text, labels: p, stopVoice, on } = said;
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
              ...(undo.waits ? {} : gesture(undo.id)),
              undo: { onUndo: () => on.undo(undo.id), expiresAt: undo.expiresAt },
            }
          : {}),
      };
    }
    default:
  }
  // La réponse arrive avec le geste d’une action irréversible : elle le suit.
  if (done)
    return {
      kind: "saying",
      id: done.id,
      text: phase.kind === "reply" ? phase.text : (done.text ?? p.done),
      ...gesture(done.id),
    };
  // Ses contenus sont au centre de l’écran (AP-90) : seule sa demande se lit ici.
  if (question && view.preview?.question === question.id)
    return { kind: "saying", id: question.id, text: question.question };
  if (question) return asks(question, said);
  switch (phase.kind) {
    case "reply":
      return {
        kind: "saying",
        id: `reply:${phase.text}`,
        text: phase.text,
        tools: [
          ...(speaking ? [{ id: TOOL.silence, label: stopVoice, icon: icon.stop }] : []),
          ...(view.opened ? [{ id: TOOL.open, label: p.open, icon: icon.open }, close] : []),
        ],
        ...(view.opened ? {} : { onPress: on.read }),
      };
    case "longReply":
      return {
        kind: "asking",
        id: `reply:${phase.text}`,
        ...(view.asked ? { lead: view.asked } : {}),
        content: <FormattedText text={phase.text} />,
        answers: [
          { id: TOOL.open, label: p.open, isPrimary: true },
          ...(speaking ? [{ id: TOOL.silence, label: stopVoice }] : []),
        ],
        onAnswer: on.tool,
        onClose: () => on.tool(TOOL.close),
      };
    case "report":
    case "failed":
      return tells(phase, said);
    default:
  }
  if (view.hearing) return { kind: "saying", id: `hearing:${view.hearing}`, text: view.hearing };
  if (view.agents) {
    const agents = agentsOf(team, p, view.sent?.agent);
    // Sans aucun agent, la ligne serait vide : Alfred dit comment lui parler.
    if (agents.length === 0) return { kind: "saying", id: "alone", text: p.idle };
    return { kind: "agents", agents, onAgent: on.agent, onAgentTool: on.stop };
  }
  if (view.sent && !view.sent.told && phase.kind === "closed")
    return view.sent.agent
      ? { kind: "saying", id: `sent:${view.sent.agent}`, by: view.sent.agent, text: p.handles }
      : { kind: "saying", id: "sent", text: p.entrusted };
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
  if (phase.kind !== "closed" || view.question || view.done) return false;
  const busy = alfred.tasks.length > 0 || agents.some((agent) => agent.id === WORKER_AGENT && agent.tasks.length > 0);
  return busy && (view.agents === true || view.hover === true || view.sent?.told === false);
}

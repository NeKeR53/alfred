/**
 * Les cartes de la pile (AP-130) : une question, une nouvelle ou un agent, dans la même forme (`CompanionCard`). Un seul
 * choix est en avant ; le reste est un lien ou une petite icône. Un clic sur le corps n’ouvre rien : « Ouvrir » et
 * l’aperçu agrandissent la carte ou ouvrent la grande vue, seulement pour ce qu’elle sait montrer (AP-145). Leurs gestes sont dans `cardActions.ts`.
 *
 * Chemin de chargement : une carte s’affiche avec ce que le cœur a déjà dit. Une image arrive après, sans la retenir.
 */
import { ChevronLeft, Copy, ExternalLink, Eye, FolderOpen, MessageSquare, Square } from "lucide-react";
import type {
  CompanionCard,
  CompanionCardAnswer,
  CompanionCardTool,
  CompanionFile,
  CompanionItem,
  CompanionSheet,
  CompanionStep,
} from "socle-ui";
import { Tuxedo } from "socle-ui";
import type { AlfredMessages } from "../../i18n";
import { formatNumber } from "../../i18n/format";
import { formatSize } from "../../lib/formatSize";
import { AgentIcon } from "../roster/agentIcon";
import type { PillFile, PillItem, PillLine, PillNotice, PillQuestion, PillReport } from "./api";
import { FormattedText } from "./FormattedText";
import { excerptOf } from "./reading/arrange";
import { isHtml } from "./reading/html";
import { type SuiteChoices, suiteCard } from "./suite";
import type { PillAgent, PillTeam } from "./team";
import { afterName, doingOf, headline, isShort, OWN_WORK } from "./words";

/** Réponses qu’Alfred ajoute à celles de l’agent. */
export const ANSWER = {
  approve: "__approve",
  /** « Autre chose… » : ce qu’il faut changer. */
  change: "__change",
  /** « Répondre… », « Lui parler… » : des mots pour celui qui parle. */
  reply: "__reply",
  retry: "__retry",
  /** Le contenu, en grand. */
  see: "__see",
  /** Le fichier, dans son application. */
  open: "__open",
  copyAll: "__copyAll",
  /** La page d’Alfred, ou la conversation. */
  go: "__go",
} as const;

/** Un choix de la question ; la suite est son identifiant. */
export const CHOICE = "choice:";

export const CARD_TOOL = {
  see: "see",
  open: "open",
  folder: "folder",
  copy: "copy",
  talk: "conversation",
  stop: "stop",
} as const;

/** Destinations d’une nouvelle qui ne sont pas une conversation (`tell.rs`, `hearing.rs`). */
const PAGE = "page:";
const MEETING = "meeting:";
/** Une réponse courte tient dans un bouton. */
const MAX_CHOICE = 24;
const MAX_CHOICES = 3;

type Labels = AlfredMessages["pill"];

export interface Drawn {
  team: PillTeam;
  labels: Labels;
  isMac: boolean;
  /** Ce qui vient d’être copié : « carte », ou « carte\nfichier ». */
  copied?: string | undefined;
  /** Les accords fermés d’une croix (AP-145). */
  putAway?: readonly PillQuestion[] | undefined;
  /** Ce que l’utilisateur a coché sur les cartes « suite ». */
  suite: SuiteChoices;
  /** Images lues, par chemin. */
  pictures: Readonly<Record<string, string>>;
}

/** « 4 min », « 2 h », « 3 j » : une carte se date d’un coup d’œil. socle-ui la relit tant que la carte est là. */
const agedFrom =
  (at: number, justNow: string) =>
  (now: number): string => {
    const minutes = Math.floor((now - at) / 60_000);
    if (minutes < 1) return justNow;
    const [value, unit] =
      minutes < 60
        ? [minutes, "minute"]
        : minutes < 24 * 60
          ? [Math.floor(minutes / 60), "hour"]
          : [Math.floor(minutes / 1440), "day"];
    return formatNumber(Number(value), { style: "unit", unit: String(unit), unitDisplay: "short" });
  };

const KINDS: Partial<Record<NonNullable<PillFile["kind"]>, NonNullable<CompanionFile["kind"]>>> = {
  image: "image",
  pdf: "pdf",
  markdown: "text",
  text: "text",
  code: "text",
  html: "text",
  word: "text",
  table: "sheet",
  sheet: "sheet",
  video: "video",
};

/** Le nom d’un chemin de Mac ou de Windows. */
const nameOf = (path: string) => path.split(/[\\/]/).at(-1) ?? path;

/** « PDF · 240 Ko ». */
function aboutOf({ path, size }: PillFile): string {
  const extension = /\.([^.]+)$/.exec(nameOf(path))?.[1]?.toUpperCase();
  return [extension, size === undefined ? undefined : formatSize(size)].filter(Boolean).join(" · ");
}

const icon = {
  see: <Eye aria-hidden="true" />,
  open: <ExternalLink aria-hidden="true" />,
  folder: <FolderOpen aria-hidden="true" />,
  copy: <Copy aria-hidden="true" />,
  talk: <MessageSquare aria-hidden="true" />,
  stop: <Square fill="currentColor" size={12} aria-hidden="true" />,
};

const copyTool = (key: string, label: string, { copied, labels }: Drawn): CompanionCardTool => ({
  id: CARD_TOOL.copy,
  label: copied === key ? labels.cards.copied : label,
  icon: icon.copy,
  shortcut: "c",
  isDone: copied === key,
});

/** Les gestes d’un fichier. Celui déjà en avant, dans les réponses, ne se répète pas. */
function fileTools(key: string, isShownHere: boolean, main: string | null, drawn: Drawn): CompanionCardTool[] {
  const { cards } = drawn.labels;
  return [
    ...(isShownHere && main !== ANSWER.see
      ? [{ id: CARD_TOOL.see, label: cards.see, icon: icon.see, shortcut: "v" }]
      : []),
    ...(main !== ANSWER.open ? [{ id: CARD_TOOL.open, label: cards.openFile, icon: icon.open }] : []),
    { id: CARD_TOOL.folder, label: drawn.isMac ? cards.finder : cards.explorer, icon: icon.folder },
    copyTool(key, cards.copyFile, drawn),
  ];
}

const talkTool = (label: string): CompanionCardTool => ({ id: CARD_TOOL.talk, label, icon: icon.talk });

/** Celui qui parle : son avatar est le même que dans la ligne des agents. */
function speaker(who: { id?: string; name: string; icon?: string | null }, { team, labels }: Drawn) {
  if (who.name === labels.name) return { by: labels.name, icon: <Tuxedo /> };
  const agent = team.agents.find((one) => (who.id ? one.id === who.id : one.name === who.name));
  const known = agent?.icon ?? who.icon;
  return {
    by: agent?.name ?? who.name,
    icon: <AgentIcon id={agent?.id ?? who.id ?? ""} {...(known ? { icon: known } : {})} size={14} />,
    ...(agent?.iconUrl ? { logo: agent.iconUrl } : {}),
    ...(agent?.hue ? { hue: agent.hue } : {}),
  };
}

/** Ce que fait l’agent dans cette conversation, à la suite de son nom (AP-121). */
function actionIn(conversation: string, name: string, { team }: Drawn): string | undefined {
  const task = team.agents.flatMap((agent) => agent.tasks).find((one) => one.conversation === conversation);
  return task?.title ? headline(afterName(name, task.title)) || undefined : undefined;
}

/** Un texte sur la carte : court, tel quel ; long ou mis en forme, il défile. */
const written = (text: string): Pick<CompanionCard, "text" | "content"> => {
  const said = text.trim();
  if (!said) return {};
  return isShort(said) ? { text: headline(said) } : { content: <FormattedText text={said} /> };
};

/** La chose en jeu, en une ligne : la carte n’a pas d’objet qui dépasse. */
function sheetLines(sheet: CompanionSheet | undefined): CompanionItem[] {
  if (!sheet) return [];
  if (sheet.kind === "change")
    return [{ id: "sheet", title: sheet.caption, detail: [sheet.before, sheet.after].filter(Boolean).join(" → ") }];
  if (sheet.kind === "place")
    return [
      { id: "sheet", title: sheet.caption, detail: [sheet.days[sheet.at], sheet.slot].filter(Boolean).join(" · ") },
    ];
  if (sheet.kind === "send") return [{ id: "sheet", title: sheet.caption, detail: sheet.body }];
  if (sheet.kind === "launch") return [{ id: "sheet", title: sheet.caption, detail: sheet.steps.join(" · ") }];
  return [{ id: "sheet", title: sheet.title, ...(sheet.kind === "confirm" ? { detail: sheet.caption } : {}) }];
}

/** Le seul contenu, s’il propose une action et que l’agent n’a pas mis de boutons : Alfred met les siens. */
export function proposalOf(question: PillQuestion) {
  const [item] = question.items;
  if (!item?.show?.action || question.items.length !== 1 || question.actions.length > 0) return null;
  return { item: item.id, show: item.show, action: item.show.action };
}

const pictureOf = (path: string, title: string, { pictures }: Drawn) =>
  pictures[path] ? [{ id: path, src: pictures[path], alt: title }] : [];

function askedLines(question: PillQuestion): CompanionItem[] {
  if (question.items.length > 0)
    return question.items.map(({ id, title, detail, status }, index) => ({
      id,
      title,
      ...(detail ? { detail } : {}),
      ...(status ? { status: status.label } : {}),
      ...(question.items.length > 1 ? { number: index + 1 } : {}),
    }));
  return question.choices.map(({ id, label, description }, index) => ({
    id,
    title: label,
    number: index + 1,
    ...(description ? { detail: description } : {}),
  }));
}

/** Des réponses courtes et égales tiennent sur la ligne des gestes. */
const areButtons = ({ choices }: PillQuestion) =>
  choices.length <= MAX_CHOICES &&
  choices.every(({ label, description }) => !description && [...label].length <= MAX_CHOICE);

/** Ce qui se juge : les deux premières images des contenus. Sa place est gardée avant que l’image arrive. */
function previewOf(question: PillQuestion, { pictures }: Drawn) {
  return question.items
    .flatMap(({ show }) => (show?.image ? [{ path: show.image, label: show.label }] : []))
    .slice(0, 2)
    .map(({ path, label }) => ({ id: path, alt: label, ...(pictures[path] ? { src: pictures[path] } : {}) }));
}

function questionCard(question: PillQuestion, drawn: Drawn): CompanionCard {
  const p = drawn.labels;
  const { cards } = p;
  const { subject, request, note, problem, room } = question;
  const action = subject ? undefined : (question.context ?? actionIn(question.conversation, question.agent, drawn));
  const preview = previewOf(question, drawn);
  const base = {
    id: question.id,
    ...speaker({ name: question.agent }, drawn),
    ...(action ? { action } : {}),
    ...(subject ? { subject, line: question.question } : {}),
    ...(request ? { request } : {}),
    ...(problem ? { problem } : {}),
    time: agedFrom(question.askedAt, cards.now),
    title: question.question,
    ...(question.full ? written(question.full) : {}),
    field: { label: cards.replyTo(question.question), placeholder: cards.replyHint, ...(note ? { value: note } : {}) },
  };
  if (question.approval) {
    const { detail, options } = question.approval;
    const said = { allow: p.approval.allow, allowAlways: p.approval.allowAlways, deny: p.approval.deny };
    return {
      ...base,
      ...(detail.trim() ? (detail.includes("\n") ? written(detail) : { code: detail.trim() }) : {}),
      // « Toujours ici » reste dans la conversation.
      answers: options
        .filter(({ kind }) => kind !== "allowAlways")
        .map(({ id, kind }) => ({
          id,
          label: said[kind],
          isPrimary: kind === "allow",
          done: kind === "allow" ? cards.allowed : cards.denied,
        })),
      tools: [talkTool(cards.conversation)],
    };
  }
  const hasShow = question.items.some((item) => item.show);
  /** « Ouvrir » : la carte grandit sur place si le contenu s’y lit, sinon la grande vue (AP-145). */
  const opener: CompanionCardAnswer[] = hasShow ? [{ id: ANSWER.see, label: cards.open, isOpener: true }] : [];
  const judged = hasShow
    ? {
        ...(preview.length > 0 ? { preview } : {}),
        isGrowable: room === "card",
      }
    : {};
  /** La note d’un contenu à juger : un champ dans la carte, et la réponse sans note quand elle est agrandie. */
  const noteField = (label: string) => ({
    label,
    placeholder: label,
    send: cards.sendNote,
    skip: cards.okNoNote,
    ...(note ? { value: note } : {}),
  });
  /** « Voir en grand » (AP-150) : sur une question en texte seul aussi. Sans place sur la carte, « Ouvrir » y va déjà. */
  const large: CompanionCardTool[] =
    hasShow && room === "full" ? [] : [{ id: CARD_TOOL.see, label: cards.large, icon: icon.see, shortcut: "v" }];
  const proposal = proposalOf(question);
  if (proposal) {
    const { show } = proposal;
    const fields = (show.fields ?? []).map(({ label, value }, index) => ({
      id: String(index),
      title: label,
      detail: value,
    }));
    // À qui part la lettre se lit toujours, même sans champs. Son texte est déjà sur la carte.
    const { sheet } = question;
    const stake = sheet?.kind === "send" ? [{ id: "sheet", title: sheet.caption }] : sheetLines(sheet);
    const lines = fields.length > 0 ? fields : stake;
    return {
      ...base,
      ...judged,
      field: noteField(cards.note),
      tools: large,
      ...(lines.length > 0 ? { items: lines } : {}),
      ...(preview.length > 0 ? {} : isHtml(show.body) ? { text: excerptOf(show) } : written(show.body)),
      answers: [
        // « Envoyé à Paul » se dit dans la barre, avec « Annuler ».
        { id: ANSWER.approve, label: proposal.action.label, isPrimary: true },
        { id: ANSWER.change, label: cards.addNote, hasField: true, done: cards.told },
        ...opener,
      ],
    };
  }
  const actions = question.actions.map(({ id, label, primary }) => ({
    id,
    label,
    isPrimary: primary === true,
    done: p.done,
  }));
  const choosing = question.items.length === 0 && question.choices.length > 0;
  const reply: CompanionCardAnswer = {
    id: ANSWER.reply,
    label: hasShow ? cards.addNote : choosing ? cards.otherChoice : cards.reply,
    hasField: true,
    done: cards.told,
  };
  if (choosing && areButtons(question))
    return {
      ...base,
      items: sheetLines(question.sheet),
      tools: large,
      answers: [
        ...question.choices.map(({ id, label }) => ({ id: `${CHOICE}${id}`, label, isChoice: true, done: p.done })),
        ...actions,
        reply,
      ],
    };
  // Un seul contenu à juger : son aperçu le dit, sans ligne à choisir.
  const isOne = question.items.length === 1 && preview.length > 0;
  const lines = isOne ? [] : askedLines(question);
  return {
    ...base,
    ...judged,
    ...(hasShow ? { field: noteField(cards.note) } : {}),
    tools: large,
    ...(lines.length > 0 ? { items: lines, hasItemChoice: true } : { items: sheetLines(question.sheet) }),
    answers: [
      ...actions,
      // Deux réponses déjà données suffisent : la voix et l’application restent pour le reste.
      ...(actions.length < 2 || hasShow ? [reply] : []),
      ...opener,
    ],
  };
}

/** Des images, des fichiers, ou une liste de contenus. */
function contentsCard(report: PillReport, lines: readonly PillLine[], drawn: Drawn): Partial<CompanionCard> {
  const { cards } = drawn.labels;
  const files = lines.flatMap(({ file }) => (file ? [file] : []));
  const [first] = files;
  if (first && files.length === 1 && lines.length === 1) {
    const main = first.kind ? ANSWER.see : ANSWER.open;
    return {
      files: [companionFile(report.id, first, main, drawn)],
      answers: [{ id: main, label: main === ANSWER.see ? cards.see : cards.openFile, isPrimary: true }],
    };
  }
  if (files.length === lines.length)
    return {
      files: files.map((file) => companionFile(report.id, file, null, drawn)),
      answers: [
        // Un document, un tableur et une vidéo se parcourent ensemble dans la grande vue.
        ...(files.some(({ kind }) => kind) ? [{ id: ANSWER.see, label: cards.see, isPrimary: true }] : []),
        { id: ANSWER.copyAll, label: drawn.copied === report.id ? cards.copied : cards.copyAll(files.length) },
      ],
    };
  const images = lines.flatMap(({ image }) => (image ? [image] : []));
  if (images.length === lines.length)
    return {
      images: lines.flatMap(({ image, title }) => (image ? pictureOf(image, title, drawn) : [])),
      answers: [{ id: ANSWER.see, label: cards.see, isPrimary: true }],
      tools:
        images.length === 1
          ? fileTools(report.id, true, ANSWER.see, drawn)
          : [copyTool(report.id, cards.copyAll(images.length), drawn)],
    };
  return {
    items: lines.map(({ id, title, detail }) => ({ id, title, ...(detail ? { detail } : {}) })),
    answers: [{ id: ANSWER.see, label: cards.read, isPrimary: true }],
  };
}

function companionFile(card: string, file: PillFile, main: string | null, drawn: Drawn): CompanionFile {
  return {
    id: file.path,
    name: nameOf(file.path),
    detail: aboutOf(file),
    kind: (file.kind && KINDS[file.kind]) ?? "other",
    tools: fileTools(`${card}\n${file.path}`, file.kind !== undefined, main, drawn),
  };
}

const isTalk = (conversation: string) => !conversation.startsWith(PAGE) && !conversation.startsWith(MEETING);

function newsCard(report: PillReport & { lines?: PillLine[] }, drawn: Drawn): CompanionCard {
  if (report.suite) {
    const card = suiteCard(report, report.suite, drawn.suite, drawn.copied === report.id);
    return {
      ...card,
      icon: <Tuxedo />,
      ...(card.tools
        ? { tools: card.tools.map((tool) => ({ ...tool, icon: <ChevronLeft aria-hidden="true" /> })) }
        : {}),
    };
  }
  const p = drawn.labels;
  const { cards } = p;
  const { agent, conversation, failed, subject, title, text, lines = [] } = report;
  const name = agent?.name ?? p.name;
  // Le sujet de la demande prend la place de ce que fait l’agent (AP-143).
  const action = subject ? undefined : actionIn(conversation, name, drawn);
  const heading = afterName(name, title ?? (failed ? p.failed : headline(text))) || headline(text);
  /** Le sujet écrit devant ne se répète pas dans le titre. */
  const told = subject ? afterName(subject, heading) : heading;
  /** Le titre le dit déjà en entier. */
  const isAllSaid = !title && isShort(text);
  /** Le texte en aperçu, mis en forme : socle-ui montre « Tout voir » s’il est coupé (AP-136). */
  const preview = { content: <FormattedText text={text} />, isBrief: true };
  const reply = { id: ANSWER.reply, label: cards.reply, hasField: true, done: cards.told };
  const base: CompanionCard = {
    id: report.id,
    ...speaker(agent ?? { name }, drawn),
    ...(action ? { action } : {}),
    // Dans la liste, sous le sujet : le titre, sinon le début de la réponse.
    ...(subject ? { subject, ...(!told ? { line: headline(afterName(subject, text)) } : {}) } : {}),
    time: agedFrom(report.at, cards.now),
    ...(told ? { title: told } : {}),
    field: { label: cards.replyTo(name), placeholder: cards.replyHint },
  };
  if (failed)
    return {
      ...base,
      isFailed: true,
      ...preview,
      ...(isTalk(conversation)
        ? { answers: [{ id: ANSWER.retry, label: cards.retry, isPrimary: true, done: cards.retried }] }
        : {}),
      tools: [
        copyTool(report.id, cards.copyError, drawn),
        ...(isTalk(conversation) ? [talkTool(cards.conversation)] : []),
      ],
    };
  if (lines.length > 0) return { ...base, ...contentsCard(report, lines, drawn) };
  const said = { ...base, ...(isAllSaid || !text.trim() ? {} : preview) };
  if (report.content || conversation.startsWith(MEETING))
    return {
      ...said,
      answers: [{ id: ANSWER.see, label: report.content ? cards.read : cards.see, isPrimary: true }],
    };
  if (conversation.startsWith(PAGE))
    return { ...said, answers: [{ id: ANSWER.go, label: cards.openPage, isPrimary: true }] };
  return { ...said, ...(report.asks ? { answers: [reply] } : {}), tools: [talkTool(cards.conversation)] };
}

export const cardOf = (notice: PillNotice, drawn: Drawn): CompanionCard =>
  notice.card === "question" ? questionCard(notice.question, drawn) : newsCard(notice, drawn);

/** Les images d’une carte, à lire sur le disque. */
export function picturesOf(notice: PillNotice): string[] {
  const found: (string | undefined)[] =
    notice.card === "question"
      ? notice.question.items.flatMap((item: PillItem) => item.show?.image ?? []).slice(0, 2)
      : (notice.lines ?? []).map(({ image }) => image);
  return found.flatMap((path) => (path ? [path] : []));
}

/** Les fichiers d’une carte : ceux de « Copier les 5 ». */
export const pathsOf = (notice: PillNotice) =>
  notice.card === "news" ? (notice.lines ?? []).flatMap(({ image, file }) => file?.path ?? image ?? []) : [];

/** Un agent, d’un clic : son plan et ce qu’il fait, dans la même carte. */
export function agentCard(id: string, drawn: Drawn): CompanionCard | null {
  const { team, labels: p, putAway = [] } = drawn;
  const { cards } = p;
  const stop = { id: CARD_TOOL.stop, label: p.activities.stop, icon: icon.stop };
  if (id.startsWith(OWN_WORK)) {
    const activity = team.own.find((one) => `${OWN_WORK}${one.id}` === id);
    if (!activity) return null;
    return {
      id,
      by: p.name,
      icon: <Tuxedo />,
      time: agedFrom(activity.startedAt, cards.now),
      title: activity.label,
      ...(activity.detail ? { text: activity.detail } : {}),
      tools: [stop, ...(activity.open ? [talkTool(p.open)] : [])],
    };
  }
  const agent = team.agents.find((one) => one.id === id);
  if (!agent) return null;
  // Un accord fermé d’une croix reste ici : l’agent l’attend toujours.
  const waits = putAway.find((question) => question.agent === agent.name);
  return waits ? questionCard(waits, drawn) : { id, ...speaker(agent, drawn), ...work(agent, stop, drawn) };
}

function work(agent: PillAgent, stop: CompanionCardTool, { labels: p }: Drawn): Partial<CompanionCard> {
  const { cards } = p;
  const [task, ...others] = agent.tasks;
  const talk = { id: ANSWER.reply, label: cards.talk, hasField: true, done: cards.told };
  const common = {
    isFailed: agent.failed === true,
    field: { label: cards.replyTo(agent.name), placeholder: cards.replyHint },
    answers: [talk],
    tools: [...(task ? [stop] : []), talkTool(cards.conversation)],
  };
  if (!task) return { ...common, text: agent.failed ? p.agents.failed : cards.rests };
  const time = agedFrom(task.startedAt, cards.now);
  if (others.length > 0)
    return {
      ...common,
      time,
      action: p.agents.tasks(agent.tasks.length),
      items: agent.tasks.map((one) => ({
        id: one.conversation,
        title: headline(one.title) || p.agents.works,
        ...(one.step && one.step !== one.title ? { detail: one.step } : {}),
      })),
    };
  const action = headline(afterName(agent.name, task.title));
  const steps = (task.plan ?? []).map(
    ({ text, status }, index): CompanionStep => ({
      id: String(index),
      title: headline(text),
      state: status === "completed" ? "done" : status === "inProgress" ? "current" : "next",
      ...(status === "inProgress" && task.doing && task.doing !== action ? { detail: task.doing } : {}),
    }),
  );
  const doing = doingOf(agent, p);
  return {
    ...common,
    time,
    ...(action ? { action } : {}),
    ...(steps.length > 0 ? { steps } : doing && doing !== action ? { text: doing } : { text: p.agents.works }),
  };
}

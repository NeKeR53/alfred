/**
 * Les cartes de la pile (AP-130) : une question, une nouvelle ou un agent, dans la même forme (`CompanionCard`). Un seul
 * choix est en avant ; chaque bouton et icône dit ce qu’il fait dans son info-bulle. La carte est un résumé court : un clic
 * sur le corps n’ouvre rien. L’icône en haut à droite (`canOpen`) ne paraît que si la carte plie un texte (AP-155). Leurs gestes sont dans `cardActions.ts`.
 * Un contenu à voir est un lien dans le texte (« Voici la maquette. », AP-163) ; l’icône agrandit la carte elle-même.
 *
 * Chemin de chargement : une carte s’affiche avec ce que le cœur a déjà dit. Une image arrive après, sans la retenir.
 */
import { ChevronLeft, Copy, ExternalLink, FolderOpen, MessageSquare, Square } from "lucide-react";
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
import { plain } from "../../lib/inlineText";
import { AgentIcon } from "../roster/agentIcon";
import type { PillFile, PillLine, PillNotice, PillQuestion, PillReport } from "./api";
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
  /** Le contenu, au centre : l’icône d’ouverture de la carte, jamais un bouton. */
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
  open: "open",
  folder: "folder",
  copy: "copy",
  talk: "conversation",
  stop: "stop",
} as const;

/** Destinations d’une nouvelle qui ne sont pas une conversation (`tell.rs`, `hearing.rs`). */
const PAGE = "page:";
const MEETING = "meeting:";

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
  open: <ExternalLink aria-hidden="true" />,
  folder: <FolderOpen aria-hidden="true" />,
  copy: <Copy aria-hidden="true" />,
  talk: <MessageSquare aria-hidden="true" />,
  stop: <Square fill="currentColor" size={12} aria-hidden="true" />,
};

const copyTool = (key: string, label: string, { copied, labels }: Drawn): CompanionCardTool => ({
  id: CARD_TOOL.copy,
  label: copied === key ? labels.cards.copied : label,
  hint: labels.cards.hints.copy,
  icon: icon.copy,
  shortcut: "c",
  isDone: copied === key,
});

/** Les gestes d’un fichier. Celui déjà en avant, dans les réponses, ne se répète pas. */
function fileTools(key: string, main: string | null, drawn: Drawn): CompanionCardTool[] {
  const { cards } = drawn.labels;
  return [
    ...(main !== ANSWER.open
      ? [{ id: CARD_TOOL.open, label: cards.openFile, hint: cards.hints.openFile, icon: icon.open }]
      : []),
    {
      id: CARD_TOOL.folder,
      label: drawn.isMac ? cards.finder : cards.explorer,
      hint: cards.hints.folder,
      icon: icon.folder,
    },
    copyTool(key, cards.copyFile, drawn),
  ];
}

const talkTool = ({ cards }: Labels): CompanionCardTool => ({
  id: CARD_TOOL.talk,
  label: cards.conversation,
  hint: cards.hints.conversation,
  icon: icon.talk,
});

/** Celui qui parle : son avatar est le même que dans la ligne des agents. */
function speaker(who: { id?: string; name: string; icon?: string | null }, { team, labels }: Drawn) {
  if (who.name === labels.name) return { by: labels.name, icon: <Tuxedo /> };
  const agent = team.agents.find((one) => (who.id ? one.id === who.id : one.name === who.name));
  const known = agent?.icon ?? who.icon;
  return {
    by: agent?.name ?? who.name,
    icon: <AgentIcon id={agent?.id ?? who.id ?? ""} icon={known} glyph={agent?.glyph} size={14} />,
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

/** L’objet d’un accord, parmi les lignes d’une carte. */
const SHEET = "sheet";

/** La chose en jeu, en une ligne : la carte n’a pas d’objet qui dépasse. */
function sheetLines(sheet: CompanionSheet | undefined): CompanionItem[] {
  if (!sheet) return [];
  if (sheet.kind === "change")
    return [{ id: SHEET, title: sheet.caption, detail: [sheet.before, sheet.after].filter(Boolean).join(" → ") }];
  if (sheet.kind === "place")
    return [
      { id: SHEET, title: sheet.caption, detail: [sheet.days[sheet.at], sheet.slot].filter(Boolean).join(" · ") },
    ];
  if (sheet.kind === "send") return [{ id: SHEET, title: sheet.caption, detail: sheet.body }];
  if (sheet.kind === "launch") return [{ id: SHEET, title: sheet.caption, detail: sheet.steps.join(" · ") }];
  return [{ id: SHEET, title: sheet.title, ...(sheet.kind === "confirm" ? { detail: sheet.caption } : {}) }];
}

/** Le seul contenu, s’il propose une action et que l’agent n’a pas mis de boutons : Alfred met les siens. */
export function proposalOf(question: PillQuestion) {
  const [item] = question.items;
  if (!item?.show?.action || question.items.length !== 1 || question.actions.length > 0) return null;
  return { item: item.id, show: item.show, action: item.show.action };
}

const pictureOf = (path: string, title: string, { pictures }: Drawn) =>
  pictures[path] ? [{ id: path, src: pictures[path], alt: title }] : [];

function askedLines(question: PillQuestion, { labels }: Drawn): CompanionItem[] {
  const { hints } = labels.cards;
  if (question.items.length > 0)
    return question.items.map(({ id, title, detail, status }, index) => ({
      id,
      title,
      hint: hints.action,
      ...(detail ? { detail } : {}),
      ...(status ? { status: status.label } : {}),
      ...(question.items.length > 1 ? { number: index + 1 } : {}),
    }));
  return question.choices.map(({ id, label, description }, index) => ({
    id,
    title: label,
    hint: description ?? hints.choice,
    number: index + 1,
    ...(description ? { detail: description } : {}),
  }));
}

/**
 * Des choix sans détail sont des boutons : socle-ui les liste, une ligne par choix, s’ils ne tiennent pas sur une ligne
 * (AP-155). Un choix expliqué est toujours une ligne.
 */
const areButtons = ({ choices }: PillQuestion) => choices.every(({ description }) => !description);

type ToSee = NonNullable<CompanionCard["toSee"]>;
type SeenKind = keyof Labels["cards"]["toSee"]["one"];
/** Un contenu à voir : son identifiant, et le nom que prend son lien parmi d’autres. */
interface Seen {
  id: string;
  title: string;
}

/** « Voici la [maquette]. » : le mot entre crochets devient le lien. */
function linked(phrase: string, id: string): ToSee {
  const [before = "", label = "", after = ""] = phrase.split(/[[\]]/);
  return [before, { id, label }, after];
}

/** « Voici les maquettes : A, B, C. », un lien par nom. */
const listed = (phrase: string, seen: readonly Seen[]): ToSee => [
  `${phrase} `,
  ...seen.flatMap(({ id, title }, at) => [...(at > 0 ? [", "] : []), { id, label: title }]),
  ".",
];

/** Une image que l’agent appelle une maquette, dans l’une des cinq langues. */
const MOCKUP = /maquette|mock-?up|wireframe|entwurf|entwürfe|maqueta|bozzett/i;

const MAIL = /\b(e-?mails?|mails?|courriels?|correos?)\b/i;

/** Le mot d’un contenu : maquette, image, document, mail (AP-163). */
function kindOf(
  show: { image?: string; file?: PillFile; mockup?: string },
  about: readonly (string | undefined)[],
  isMail = false,
): SeenKind {
  const isImage = Boolean(show.image) || show.file?.kind === "image";
  if (show.mockup) return "mockup";
  if ((isImage || show.file?.kind === "html") && about.some((text) => text && MOCKUP.test(text))) return "mockup";
  return isImage ? "image" : show.file ? "document" : isMail ? "mail" : "content";
}

/** Des contenus de même genre, nommés : images, maquettes ou documents. Le reste a ses lignes. */
function seenTogether(seen: readonly Seen[], kinds: readonly SeenKind[], { labels }: Drawn): ToSee | undefined {
  const { one, many } = labels.cards.toSee;
  const [first] = seen;
  const [kind] = kinds;
  if (!first || !kind || !kinds.every((other) => other === kind)) return undefined;
  if (seen.length === 1) return linked(one[kind], first.id);
  return kind === "mail" || kind === "content" ? undefined : listed(many[kind], seen);
}

/**
 * Les contenus d’une question, dits dans le texte de la carte, chacun par son lien (AP-163). Des mails, des textes ou des
 * contenus décrits gardent leurs lignes : leur titre est alors le lien.
 */
function seenIn(question: PillQuestion, drawn: Drawn): { toSee?: ToSee; items?: CompanionItem[] } {
  const { items, sheet } = question;
  const isPicked = items.some((item) => !item.show);
  if (items.length === 0 || isPicked) return {};
  const kinds = items.map(({ title, show }) =>
    kindOf(
      show ?? {},
      [title, show?.label, question.question, question.subject],
      sheet?.kind === "send" || MAIL.test(title),
    ),
  );
  const isAlone = items.length === 1;
  const isPlain = isAlone ? kinds[0] !== "content" : items.every(({ detail, status }) => !detail && !status);
  const toSee = isPlain || proposalOf(question) ? seenTogether(items, kinds, drawn) : undefined;
  if (toSee)
    return {
      toSee,
      items: isAlone && kinds[0] !== "image" && kinds[0] !== "mockup" ? askedLines(question, drawn) : [],
    };
  return { items: askedLines(question, drawn).map((line) => ({ ...line, isLink: true })) };
}

function questionCard(question: PillQuestion, drawn: Drawn): CompanionCard {
  const p = drawn.labels;
  const { cards } = p;
  const { hints } = cards;
  const { subject, request, note, problem } = question;
  const action = subject ? undefined : (question.context ?? actionIn(question.conversation, question.agent, drawn));
  const { toSee, items: seenLines } = seenIn(question, drawn);
  // Un contenu à juger : il s’ouvre au centre par son lien, et la réponse libre est une note sur lui.
  const isJudged = question.items.some((item) => item.show);
  const base = {
    id: question.id,
    ...speaker({ name: question.agent }, drawn),
    ...(action ? { action } : {}),
    ...(subject ? { subject, line: question.question } : {}),
    ...(request ? { request } : {}),
    ...(problem ? { problem } : {}),
    // L’icône agrandit la carte elle-même : elle paraît dès qu’un de ses textes est plié (socle-ui, AP-163).
    ...(toSee ? { toSee } : {}),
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
          hint: kind === "allow" ? hints.allow : hints.deny,
          isPrimary: kind === "allow",
          done: kind === "allow" ? cards.allowed : cards.denied,
        })),
      tools: [talkTool(p)],
    };
  }
  /** La note d’un contenu à juger : un champ dans la carte, envoyé par Entrée. */
  const noteField = { field: { label: cards.note, placeholder: cards.note, ...(note ? { value: note } : {}) } };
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
    const stake = sheet?.kind === "send" ? [{ id: SHEET, title: sheet.caption }] : sheetLines(sheet);
    const lines = fields.length > 0 ? fields : stake;
    return {
      ...base,
      ...noteField,
      // Ce que la carte plie est le contenu : son lien l’ouvre.
      canOpen: false,
      ...(lines.length > 0 ? { items: lines } : {}),
      ...(show.image ? {} : isHtml(show.body) ? { text: excerptOf(show) } : written(show.body)),
      answers: [
        // « Envoyé à Paul » se dit dans la barre, avec « Annuler ».
        { id: ANSWER.approve, label: proposal.action.label, hint: hints.approve, isPrimary: true },
        { id: ANSWER.change, label: cards.addNote, hint: hints.change, hasField: true, done: cards.told },
      ],
    };
  }
  const actions = question.actions.map(({ id, label, primary }) => ({
    id,
    label,
    hint: hints.action,
    isPrimary: primary === true,
    done: p.done,
  }));
  const choosing = question.items.length === 0 && question.choices.length > 0;
  const reply: CompanionCardAnswer = {
    id: ANSWER.reply,
    label: isJudged ? cards.addNote : choosing ? cards.otherChoice : cards.reply,
    hint: isJudged ? hints.change : hints.reply,
    hasField: true,
    done: cards.told,
  };
  if (choosing && areButtons(question))
    return {
      ...base,
      items: sheetLines(question.sheet),
      answers: [
        ...question.choices.map(({ id, label }) => ({
          id: `${CHOICE}${id}`,
          label,
          hint: hints.choice,
          isChoice: true,
          done: p.done,
        })),
        ...actions,
        reply,
      ],
    };
  const lines = seenLines ?? askedLines(question, drawn);
  // Une ligne ne se clique que si la prendre est une réponse : un contenu s’ouvre par son lien.
  const isPicked = question.items.length === 0 || question.items.some((item) => !item.show);
  return {
    ...base,
    ...(isJudged ? noteField : {}),
    ...(lines.length > 0
      ? { items: lines, ...(isPicked ? { hasItemChoice: true } : {}) }
      : { items: sheetLines(question.sheet) }),
    answers: [
      ...actions,
      // Deux réponses déjà données suffisent : la voix et l’application restent pour le reste.
      ...(actions.length < 2 || isJudged ? [reply] : []),
    ],
  };
}

/** Des images, des fichiers, ou une liste de contenus. */
function contentsCard(report: PillReport, lines: readonly PillLine[], drawn: Drawn): Partial<CompanionCard> {
  const { cards } = drawn.labels;
  const files = lines.flatMap(({ file }) => (file ? [file] : []));
  const [first] = files;
  if (first && files.length === 1 && lines.length === 1) {
    const main = first.kind ? null : ANSWER.open;
    return {
      files: [companionFile(report.id, first, main, drawn)],
      canOpen: false,
      // Un fichier que le centre ne sait pas montrer n’a pas de lien.
      ...(first.kind
        ? { toSee: linked(cards.toSee.one.document, lines[0]?.id ?? "") }
        : { answers: [{ id: ANSWER.open, label: cards.openFile, hint: cards.hints.openFile, isPrimary: true }] }),
    };
  }
  if (files.length === lines.length) {
    const shown = lines.find(({ file }) => file?.kind);
    return {
      files: files.map((file) => companionFile(report.id, file, null, drawn)),
      // Un document, un tableur et une vidéo se parcourent ensemble au centre.
      ...(shown ? { toSee: linked(cards.toSee.documents, shown.id) } : {}),
      canOpen: false,
      answers: [
        {
          id: ANSWER.copyAll,
          label: drawn.copied === report.id ? cards.copied : cards.copyAll(files.length),
          hint: cards.hints.copyAll(files.length),
          isPrimary: true,
        },
      ],
    };
  }
  const images = lines.flatMap(({ image }) => (image ? [image] : []));
  if (images.length === lines.length)
    return {
      images: lines.flatMap(({ image, title }) => (image ? pictureOf(image, title, drawn) : [])),
      toSee: seenTogether(
        lines,
        lines.map((line) => kindOf(line, [line.title, report.title, report.subject, report.text])),
        drawn,
      ),
      canOpen: false,
      tools:
        images.length === 1
          ? fileTools(report.id, null, drawn)
          : [copyTool(report.id, cards.copyAll(images.length), drawn)],
    };
  return {
    items: lines.map(({ id, title, detail }) => ({ id, title, isLink: true, ...(detail ? { detail } : {}) })),
    canOpen: false,
  };
}

function companionFile(card: string, file: PillFile, main: string | null, drawn: Drawn): CompanionFile {
  return {
    id: file.path,
    name: nameOf(file.path),
    detail: aboutOf(file),
    kind: (file.kind && KINDS[file.kind]) ?? "other",
    tools: fileTools(`${card}\n${file.path}`, main, drawn),
  };
}

const isTalk = (conversation: string) => !conversation.startsWith(PAGE) && !conversation.startsWith(MEETING);

function newsCard(report: PillReport & { lines?: PillLine[]; opened?: boolean }, drawn: Drawn): CompanionCard {
  if (report.suite) {
    const card = suiteCard(report, report.suite, drawn.suite, drawn.copied === report.id);
    return {
      ...card,
      // Le texte entier de la réunion, au centre.
      ...(report.content || report.conversation.startsWith(MEETING) ? { canOpen: true } : {}),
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
  /** Le texte, mis en forme : la carte en montre trois lignes, le centre le reste (AP-155). */
  const preview = { content: <FormattedText text={text} /> };
  const reply = { id: ANSWER.reply, label: cards.reply, hint: cards.hints.reply, hasField: true, done: cards.told };
  const base: CompanionCard = {
    id: report.id,
    ...speaker(agent ?? { name }, drawn),
    // `meta` prend la place du sujet ou de l’action dans l’en-tête : le sujet y reste écrit devant.
    ...(report.opened ? { meta: subject ? `${subject}, ${cards.opened}` : cards.opened } : {}),
    ...(action ? { action } : {}),
    // Dans la liste, sous le sujet : le titre, sinon le début de la réponse.
    ...(subject ? { subject, ...(!told ? { line: headline(afterName(subject, text)) } : {}) } : {}),
    time: agedFrom(report.at, cards.now),
    ...(told ? { title: told } : {}),
    field: { label: cards.replyTo(name), placeholder: cards.replyHint },
    // Un contenu gardé ou une réunion : le centre a plus que la carte. Sinon, seul un texte plié le dit (socle-ui).
    ...(report.content || conversation.startsWith(MEETING) ? { canOpen: true } : {}),
  };
  if (failed)
    return {
      ...base,
      isFailed: true,
      ...preview,
      ...(isTalk(conversation)
        ? {
            answers: [
              { id: ANSWER.retry, label: cards.retry, hint: cards.hints.retry, isPrimary: true, done: cards.retried },
            ],
          }
        : {}),
      tools: [copyTool(report.id, cards.copyError, drawn), ...(isTalk(conversation) ? [talkTool(p)] : [])],
    };
  const said = { ...base, ...(isAllSaid || !text.trim() ? {} : preview) };
  const [only] = lines;
  // Un mail ou un texte à part : la carte garde sa phrase, et le mot en est le lien.
  if (only && lines.length === 1 && !only.image && !only.file)
    return {
      ...said,
      canOpen: false,
      toSee: linked(cards.toSee.one[MAIL.test(`${only.title} ${told}`) ? "mail" : "content"], only.id),
      ...(report.asks ? { answers: [reply] } : {}),
    };
  if (lines.length > 0) return { ...base, ...contentsCard(report, lines, drawn) };
  if (report.content || conversation.startsWith(MEETING))
    return { ...said, ...(report.asks ? { answers: [reply] } : {}) };
  if (conversation.startsWith(PAGE))
    return {
      ...said,
      answers: [{ id: ANSWER.go, label: cards.openPage, hint: cards.hints.openPage, isPrimary: true }],
    };
  return { ...said, ...(report.asks ? { answers: [reply] } : {}), tools: [talkTool(p)] };
}

const optional = (text: string | undefined) => (text === undefined ? undefined : plain(text));

/**
 * Une carte ne met en forme que son contenu (`content`, en Markdown) : ailleurs, les signes partent (AP-183). Une
 * commande (`code`), ce que l’utilisateur a écrit (`field.value`) et l’objet d’un accord (`SHEET` : la lettre, la
 * nouvelle valeur) restent tels quels.
 */
function unsigned(card: CompanionCard): CompanionCard {
  const clean = { ...card };
  for (const key of ["by", "action", "subject", "line", "request", "problem", "title", "text", "meta"] as const) {
    const text = optional(clean[key]);
    if (text !== undefined) clean[key] = text;
  }
  if (clean.field)
    clean.field = {
      ...clean.field,
      label: plain(clean.field.label),
      placeholder: optional(clean.field.placeholder) ?? "",
    };
  if (Array.isArray(clean.toSee))
    clean.toSee = clean.toSee.map((part) => (typeof part === "string" ? part : { ...part, label: plain(part.label) }));
  if (clean.items)
    clean.items = clean.items.map((item) => ({
      ...item,
      title: plain(item.title),
      ...(item.detail && item.id !== SHEET ? { detail: plain(item.detail) } : {}),
      ...(item.status ? { status: plain(item.status) } : {}),
      ...(item.hint ? { hint: plain(item.hint) } : {}),
    }));
  if (clean.answers)
    clean.answers = clean.answers.map((answer) => ({
      ...answer,
      label: plain(answer.label),
      ...(answer.hint ? { hint: plain(answer.hint) } : {}),
    }));
  if (clean.steps)
    clean.steps = clean.steps.map((step) => ({
      ...step,
      title: plain(step.title),
      ...(step.detail ? { detail: plain(step.detail) } : {}),
    }));
  return clean;
}

export const cardOf = (notice: PillNotice, drawn: Drawn): CompanionCard =>
  unsigned(notice.card === "question" ? questionCard(notice.question, drawn) : newsCard(notice, drawn));

/** Les images d’une carte, à lire sur le disque. */
export function picturesOf(notice: PillNotice): string[] {
  // Une image à juger ne se montre qu’au centre.
  const found: (string | undefined)[] =
    notice.card === "question" ? [] : (notice.lines ?? []).map(({ image }) => image);
  return found.flatMap((path) => (path ? [path] : []));
}

/** Les fichiers d’une carte : ceux de « Copier les 5 ». */
export const pathsOf = (notice: PillNotice) =>
  notice.card === "news" ? (notice.lines ?? []).flatMap(({ image, file }) => file?.path ?? image ?? []) : [];

/** Un agent, d’un clic : son plan et ce qu’il fait, dans la même carte. */
export function agentCard(id: string, drawn: Drawn): CompanionCard | null {
  const card = cardForAgent(id, drawn);
  return card && unsigned(card);
}

function cardForAgent(id: string, drawn: Drawn): CompanionCard | null {
  const { team, labels: p, putAway = [] } = drawn;
  const { cards } = p;
  const stop = { id: CARD_TOOL.stop, label: p.activities.stop, hint: cards.hints.stop, icon: icon.stop };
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
      tools: [stop, ...(activity.open ? [{ ...talkTool(p), label: p.open }] : [])],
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
  const talk = { id: ANSWER.reply, label: cards.talk, hint: cards.hints.talk, hasField: true, done: cards.told };
  const common = {
    isFailed: agent.failed === true,
    field: { label: cards.replyTo(agent.name), placeholder: cards.replyHint },
    answers: [talk],
    tools: [...(task ? [stop] : []), talkTool(p)],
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

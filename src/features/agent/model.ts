/** Modèle d’une conversation d’agent, tel qu’Alfred l’affiche et l’enregistre. */

import { messages } from "../../i18n";
import { plain } from "../../lib/inlineText";
import type { FileLines } from "../../lib/types";
import type {
  ActivityAction,
  ActivityKind,
  ActivityStatus,
  AgentTask,
  ApprovalRequest,
  Autonomy,
  LaunchedModel,
  PlanStep,
  Provider,
} from "./harness";
import { type ComposerReference, type ComposerReferenceMention, referenceInstructions } from "./lib/composerReferences";
import type { TaskCourse } from "./taskCourse";

export interface Attachment {
  path: string;
  name: string;
  mimeType?: string;
}

/** Collage long, replié dans le message sous forme de bloc de contexte. */
export interface PastedContext {
  id: string;
  title: string;
  text: string;
  /**
   * Contexte pour l’agent seul : envoyé avec le message, mais jamais affiché (ni dans la saisie, ni dans le relevé).
   * Par exemple la description de ce qu’encadre « Corriger un élément » : l’utilisateur ne voit que la capture.
   */
  hidden?: boolean;
}

export interface UserMessage {
  text: string;
  attachments: Attachment[];
  contexts: PastedContext[];
  /** Commandes, skills et fichiers choisis par `/` et `@` ; leur mention reste dans `text`. */
  /** Références citées ; celles d’un message récent gardent leur position dans le texte (`id`, `offset`). */
  references?: (ComposerReference | ComposerReferenceMention)[];
  /** Demande dictée : la réponse de l’agent est lue à voix haute (Réglages › Voix). */
  spoken?: boolean;
  /** Mission confiée par un autre agent dans ce fil (AP-46) : qui l’a confiée, et la tâche que ce tour mène. */
  mission?: MessageMission;
  /** Ce que ce message fait faire, en quelques mots : titre de la mission, nom de l’automatisation (`agentLabel.ts`). */
  action?: string;
}

export interface MessageMission {
  task: string;
  /** Conversation qui a confié la mission. */
  coordinator: string;
  from: string;
  to: string;
}

export type TurnItem =
  | {
      kind: "message";
      id: string;
      content: string;
      /** Dernier fragment reçu : la surveillance du silence compare les activités aux réponses, comme OneApp. */
      occurredAt?: number;
    }
  | {
      kind: "activity";
      id: string;
      activityKind: ActivityKind;
      title: string;
      detail?: string;
      actions?: ActivityAction[];
      content?: string;
      images?: string[];
      files?: string[];
      status: ActivityStatus;
      /** Dernière mise à jour reçue du CLI. */
      occurredAt?: number;
    };

export interface Turn {
  id: string;
  user: UserMessage;
  items: TurnItem[];
  status: "running" | "done" | "error" | "cancelled";
  error?: string;
  /**
   * Remise du message au harnais, tant que le modèle ne le traite pas, d’après les accusés du harnais
   * (`delivery`) : `sending` (ouverture ou reprise de la session, envoi), `received` (le harnais l’a reçu). Absente :
   * traité, ou tour d’avant ce suivi. Jamais enregistrée.
   */
  delivery?: "sending" | "received";
  /** Le message n’a pas pu être remis au harnais : le tour a échoué avant que l’agent le lise. */
  undelivered?: boolean;
  /** AP-185 : le lancement n’a pas répondu à temps ; « Réessayer » le relance. */
  notStarted?: boolean;
  startedAt: number;
  endedAt?: number;
  /**
   * Photos de l’espace au début et à la fin du tour : deux arbres git écrits sans commit, qui permettent d’annuler ce
   * que l’agent a modifié. L’arbre de fin manque tant que le tour tourne.
   */
  snapshot?: TurnSnapshot;
  /** Pourquoi ce tour ne peut pas être annulé : espace sans dépôt git, photo impossible. */
  undoUnavailable?: string;
  /** Commit de l’espace d’un tour d’avant les photos, du temps où Alfred commitait chaque tour. */
  commit?: string;
  /** Fichiers de l’espace modifiés par ce tour. */
  changedFiles?: string[];
  /** Lignes ajoutées et retirées par fichier modifié ; absent pour un fichier binaire ou un tour plus ancien. */
  changedLines?: Record<string, FileLines>;
  /**
   * Tour relancé (« Relancer l’exécution ») : il reprend le message du tour `retryOf`. Dans OneApp, une relance
   * rattache un nouveau tour au même message, qui n’apparaît qu’une fois dans le fil.
   */
  retryOf?: string;
  /**
   * Jetons du tour rapportés par le harnais (AP-17) : entrée (cache compris) et sortie. Absent : harnais qui ne les
   * rapporte pas (OpenCode) ou tour d’avant ce suivi ; l’activité de l’agent ne les montre alors pas.
   */
  usage?: { input: number; output: number };
  /**
   * Fait par Alfred sans tour du modèle (action préparée, AP-111), et pas encore dit au modèle : son prochain message le
   * lui apprend.
   */
  untold?: boolean;
}

interface TurnSnapshot {
  before: string;
  after?: string;
}

/** Document d’une page auquel une conversation est liée : identifiant propre à la page, et titre montré. */
export interface PageDocument {
  id: string;
  title: string;
}

/** Longueur maximale de l’identifiant et du titre d’un document de page. */
const MAX_DOCUMENT_TEXT = 200;

/** Document donné par une page ; mal formé, il est refusé (`undefined`). Sans titre, l’identifiant en sert. */
export function pageDocumentOf(value: unknown): PageDocument | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
  const source = value as Record<string, unknown>;
  const id = typeof source.id === "string" ? source.id.trim() : "";
  if (!id || id.length > MAX_DOCUMENT_TEXT) return undefined;
  const title = typeof source.title === "string" && source.title.trim() ? source.title.trim() : id;
  return { id, title: title.slice(0, MAX_DOCUMENT_TEXT) };
}

/**
 * Élément qu’un module montre à droite de la conversation, ouvert par l’agent (`alfred view open`) : un onglet du
 * panneau. Sa clé le nomme (par défaut la vue) ; la vue (`module/vue`) le dessine avec les données que l’agent lui
 * passe. Enregistré avec la conversation : il revient quand on la rouvre.
 */
export interface ConversationView {
  key: string;
  view: string;
  title: string;
  data: unknown;
  /** Date de la dernière ouverture ou mise à jour par l’agent. */
  at: number;
}

/** Onglet « Suivi » du panneau de droite : ce qui tourne, ce qui arrive, ce qui a été produit. */
export const DETAILS_TAB = "details";

/** Harnais, modèle et effort nommés par la fiche d’un agent. */
export interface CardSettings {
  provider?: Provider;
  model?: string;
  effort?: string;
}

export interface Conversation {
  id: string;
  title: string;
  provider: Provider;
  model?: string;
  effort?: string;
  /** Derniers réglages de la fiche reçus par le fil d’un agent (AP-135, `cardSettings.ts`). */
  card?: CardSettings;
  /** Dossier de travail de la conversation. */
  cwd: string;
  autonomy: Autonomy;
  /** Mode choisi sous la saisie : il passe avant celui de la fiche de l’agent (AP-100, `autonomy.ts`). */
  autonomyOwn?: boolean;
  createdAt: number;
  updatedAt: number;
  archived: boolean;
  unread: boolean;
  /** Faux tant qu’aucun message n’a été envoyé : un brouillon n’apparaît pas dans la liste. */
  started: boolean;
  /** Session du harnais, reprise au message suivant. */
  sessionId?: string;
  /** Dernier modèle que le harnais a déclaré avoir lancé ici : la version exacte derrière un alias. */
  launched?: LaunchedModel;
  /**
   * Page qui a lancé la conversation (mode agentique). `agent` : conversation d’une page agent ; son accord et son
   * périmètre sont revus à chaque ouverture de session. `cwd` : dossier prévu par la page, pour le distinguer d’un
   * dossier choisi par l’utilisateur.
   */
  origin?: {
    reference: string;
    title: string;
    agent?: boolean;
    cwd?: string;
    /** Questions d’exemple d’une conversation placée par une page. */
    suggestions?: string[];
    /**
     * Document de la page sur lequel porte la conversation (`agents.create` avec `document`) : la page retrouve ses
     * conversations par document, et rouvre le document avec la conversation. Identifiant et titre donnés par la page.
     */
    document?: PageDocument;
  };
  /**
   * Module avec lequel l’utilisateur travaille dans cette conversation Alfred (choisi dans la saisie, avant le premier
   * message ; fixé ensuite). Le cœur en tire le périmètre de l’agent, ses skills et ses fonctions
   * (`agentModules.bind`). Absent : Alfred, sans module.
   */
  module?: string;
  /**
   * Agent d’Alfred qui tient la conversation (AP-6, `src/features/roster`), choisi avant le premier message et fixé
   * ensuite. Absent : Alfred, l’agent principal (toutes les conversations d’avant les agents).
   */
  agent?: string;
  /** Éléments que les modules montrent à droite de la conversation, dans l’ordre d’ouverture (`alfred view open`). */
  views?: ConversationView[];
  /** Onglet affiché du panneau de droite : la clé d’un élément, ou `DETAILS_TAB`. */
  tab?: string;
  /** Panneau des éléments fermé par l’utilisateur : il se rouvre à la prochaine demande de l’agent. */
  viewsHidden?: boolean;
  /** Conversation coordinatrice : elle confie des tâches à d’autres agents (outils de délégation). */
  coordinator?: boolean;
  /** Coordinatrice dont cette conversation est la tâche déléguée, et la clé de cette tâche. */
  parent?: string;
  taskKey?: string;
  /**
   * Tâche portée par un module qui a son propre modèle (`delegate` avec `module`) : le harnais et le modèle du module,
   * son nom et son secret. La coordinatrice le montre : « Tâche confiée à OpenCode · qwen3 (module Notes) ».
   */
  entrusted?: { provider: Provider; model?: string; module: string; secret?: boolean };
  /** Aperçu du dernier message de l’agent, pour la liste. */
  preview?: string;
  /** Date d’archivage, pour Réglages › Agents archivés ; absente tant que la conversation est visible. */
  archivedAt?: number;
  /** Titre à faire déterminer par le modèle de nommage (`titling.ts`) ; un renommage manuel l’efface. */
  autoTitle?: boolean;
  /** Conversation d’où celle-ci repart (« Repartir d’ici ») : son historique est rejoué à la première session. */
  forkedFrom?: { id: string; title: string };
  /**
   * Fil de son agent (AP-15, `thread.ts`) : la seule conversation que l’utilisateur voit pour cet agent. Elle change de
   * session du harnais derrière l’écran (`session`).
   */
  thread?: boolean;
  /** Session du harnais en cours dans le fil : son premier tour, quand et pourquoi elle s’est ouverte. */
  session?: { turn: string; startedAt: number; reason: "stale" | "long" | "fresh"; topic?: string };
  /**
   * Anciens échanges du fil d’un agent, rangés par le cœur (AP-122) : le fil d’où ils viennent (`of`), leur mois
   * (« 2026-11 ») et la partie quand le mois en a plusieurs. Une archive se lit, on n’y écrit pas.
   */
  archive?: { of: string; month: string; part: number };
  /** Fin du dernier échange rangé en archive ; absente tant que le fil est entier. */
  archivedUntil?: number;
  /** L’agent a demandé une session neuve (`fresh_start`) : elle s’ouvre au message suivant. */
  freshStart?: { reason: string; at: number; summarized?: boolean };
  /** Statut du dernier tour, gardé dans l’en-tête : la liste en tire l’état sans charger les tours. */
  lastStatus?: Turn["status"];
  /**
   * Question bloquante qui termine la dernière réponse (bloc `alfred-question`), tant que l’utilisateur n’a pas
   * répondu : la conversation « attend votre réponse », comme dans OneApp.
   */
  pendingQuestion?: string;
  /** Dernier plan de l’agent, montré dans le panneau « Détails de la conversation » et enregistré avec elle. */
  plan?: PlanStep[];
  /** File d’attente enregistrée, comme dans OneApp : elle est rendue à la session vivante au chargement. */
  queued?: QueuedMessage[];
  turns: Turn[];
}

/** En-tête d’une conversation, sans ses tours : ce que la liste charge. */
export type ConversationHeader = Omit<Conversation, "turns" | "queued">;

/** Question posée par un outil d’Alfred au milieu d’un tour (emplacement d’une page). */
export interface AgentQuestion {
  requestId: string;
  kind: "placement";
  payload: Record<string, unknown>;
}

/** État vivant d’une conversation, jamais enregistré. */
export interface ConversationRuntime {
  status: "idle" | "connecting" | "responding";
  /**
   * Un harnais se lance ou reprend sa session pour ce tour. Faux quand la session déjà ouverte sert : le tour se
   * prépare (photo de l’espace), sans connexion. Non enregistré.
   */
  launching?: boolean;
  approvals: ApprovalRequest[];
  questions: AgentQuestion[];
  /** Messages écrits pendant une réponse : envoyés l’un après l’autre dès que l’agent a fini. Non enregistrés. */
  queued: QueuedMessage[];
  /** Tâches de l’agent : celles de la session, et les travaux de sous-agent relus du disque (`loadTasks`). */
  tasks?: Record<string, AgentTask>;
  /** Déroulé reçu de chaque sous-agent de `tasks` ; gardé sur le disque par le cœur, pas dans la conversation. */
  courses?: Record<string, TaskCourse>;
  /**
   * Le plan a été posé pendant la réponse en cours : il se suit au-dessus de la saisie. Faux dès qu’un message part,
   * pour qu’un plan d’une réponse passée n’y revienne pas. Non enregistré.
   */
  planLive?: boolean;
}

export interface QueuedMessage {
  id: string;
  message: UserMessage;
  /** En train de partir (glissé dans la réponse en cours) : il quitte la file dès que le harnais l’a reçu. */
  sending?: boolean;
  /**
   * Mots de l’utilisateur envoyés pendant une réponse : ils ne passent jamais par la file. Il reste « en cours d’envoi » (en
   * pointillés dans le relevé) jusqu’à ce qu’il soit glissé dans la réponse ou parte dans son propre tour.
   */
  immediate?: boolean;
  /** Le harnais a échoué sans dire s’il l’a reçu : son accusé, ou la fin du tour, décide. */
  unsure?: boolean;
}

/** File plafonnée comme dans OneApp : au-delà, le message est refusé. */
export const MAX_QUEUED_MESSAGES = 50;
/** Longueur maximale d’un titre de conversation, comme dans OneApp. */
export const MAX_TITLE_LENGTH = 80;
/** Message envoyé quand seules des pièces jointes partent, comme dans OneApp. */
const ATTACHMENTS_ONLY_TEXT = "Analyse les fichiers joints.";
/** Texte transmis quand le message ne contient que des références. */
const REFERENCES_ONLY_TEXT = "Applique les références sélectionnées.";

/** Titre nettoyé : espaces réduits, 80 caractères au plus ; vide, il n’est pas retenu. */
export function cleanConversationTitle(title: string): string {
  return title.replace(/\s+/g, " ").trim().slice(0, MAX_TITLE_LENGTH);
}

/** Texte d’un message fait seulement de collages, comme dans OneApp. */
const PASTES_ONLY_TEXT = "Traite les données jointes selon la demande en cours.";

/**
 * Texte réellement envoyé au harnais : le message, puis chaque bloc de contexte délimité, puis les consignes des
 * références, comme le contexte de OneApp (sans balise autour).
 */
export function outgoingText(message: UserMessage): string {
  const contexts = message.contexts.map(
    (context) => `\n\n<contexte titre="${context.title.replace(/"/g, "'")}">\n${context.text}\n</contexte>`,
  );
  const references = message.references?.length ? `\n\n${referenceInstructions(message.references)}` : "";
  // Un message fait seulement de références ou de collages part avec une consigne, comme dans OneApp.
  const text =
    message.text.trim() ||
    (message.contexts.length ? PASTES_ONLY_TEXT : message.references?.length ? REFERENCES_ONLY_TEXT : "");
  return `${text}${contexts.join("")}${references}`.trim();
}

/**
 * Message prêt à partir, comme l’envoi de OneApp : vide, il est refusé ; fait seulement de pièces jointes, il reçoit
 * le texte « Analyse les fichiers joints. ».
 */
export function preparedMessage(message: UserMessage): UserMessage {
  const text = message.text.trim();
  if (!text && !message.attachments.length && !message.contexts.length && !message.references?.length)
    throw new Error(messages().agent.store.typeMessage);
  if (text || message.contexts.length || message.references?.length) return message;
  return { ...message, text: ATTACHMENTS_ONLY_TEXT };
}

const NOTICE_PREFIX = "avis-";

/**
 * Avis d’Alfred dans le fil (reprise impossible, historique raccourci), montré comme une activité. Il n’est pas un
 * travail de l’agent, et ne part pas dans l’historique rejoué, qui ne reprend que les messages.
 */
export function noticeItem(title: string, content: string): TurnItem {
  return {
    kind: "activity",
    id: `${NOTICE_PREFIX}${crypto.randomUUID()}`,
    activityKind: "analysis",
    title,
    content,
    status: "completed",
    occurredAt: Date.now(),
  };
}

export const isNotice = (item: TurnItem): boolean => item.kind === "activity" && item.id.startsWith(NOTICE_PREFIX);

/** Sortie d’outil, commande ou raisonnement gardée en mémoire par activité : au-delà, seule la fin est gardée. */
export const MAX_ACTIVITY_CONTENT = 32_000;
/** Même règle à l’enregistrement, plus serrée : le détail complet reste dans le harnais. */
const MAX_STORED_ACTIVITY_CONTENT = 4000;
const omittedActivityStart = () => `${messages().agent.omittedStart}\n`;

/**
 * Une commande ou un outil peut produire des mégaoctets de sortie : gardée en entier, elle était recopiée à chaque
 * fragment, redessinée et réenregistrée. La fin, qui porte le résultat ou l’erreur, est gardée, comme dans OneApp.
 * Le relevé d’un fichier modifié reste intact.
 */
export function boundedActivityContent(
  content: string,
  activityKind?: ActivityKind,
  limit = MAX_ACTIVITY_CONTENT,
): string {
  if (activityKind === "file" || content.length <= limit) return content;
  const omitted = omittedActivityStart();
  return omitted + content.slice(-(limit - omitted.length));
}

/** Relevé compact à enregistrer : les sorties d’outils longues sont tronquées, le détail reste dans le harnais. */
export function compactForStorage(conversation: Conversation): Conversation {
  const clip = (value: string | undefined) =>
    value === undefined ? value : boundedActivityContent(value, undefined, MAX_STORED_ACTIVITY_CONTENT);
  return {
    ...conversation,
    turns: conversation.turns.map(({ delivery: _delivery, ...turn }) => ({
      ...turn,
      items: turn.items.map((item) =>
        item.kind === "activity"
          ? {
              ...item,
              content: clip(item.content),
              detail: clip(item.detail),
              images: item.images?.filter((image) => !image.startsWith("data:")),
            }
          : item,
      ),
    })),
  };
}

/** Titre tiré d’un message, comme `agentTitle` de OneApp : sa première ligne non vide, 60 caractères au plus. */
export function conversationTitle(text: string): string {
  const line = text.split("\n").find((item) => item.trim()) ?? "";
  const cleaned = line.replace(/\s+/g, " ").trim();
  return cleaned.length > 60 ? `${cleaned.slice(0, 59).trimEnd()}…` : cleaned || messages().agent.newConversation;
}

/**
 * Texte d’une réponse sans sa mise en forme Markdown, pour un aperçu sur une ligne (liste des conversations,
 * notification) : `**Notes**` devient `Notes`, un lien garde son libellé.
 */
export function plainText(markdown: string): string {
  return plain(markdown).replace(/\s+/g, " ").trim();
}

/** Début d’une ligne de sujet : ce qui peut encore l’être pendant que la réponse s’écrit. */
const SUBJECT_MARK = "<!-- sujet";
const SUBJECT_LINE = /^\s*<!--\s*sujet\s*:/i;

/** Une réponse telle qu’elle se lit, et ce que l’agent y marque. */
export interface ReadReply {
  /** Sans la ligne du sujet ni les balises de la phrase à dire. */
  text: string;
  /** Sans la ligne du sujet, balises gardées : ce que le cœur lit. */
  marked: string;
  subject?: string;
  /** La demande en une phrase (AP-145). */
  request?: string;
  /** La phrase à dire à voix haute (AP-145). */
  say?: string;
}

/** Une balise coupée en fin de texte, pendant que la réponse s’écrit. */
const PARTIAL_SAY = /<\/?(?:s(?:a(?:y(?: (?:a(?:l(?:o(?:u(?:d)?)?)?)?)?)?)?)?)?$/i;

/** Retire les balises de la phrase à dire, hors du code, et rend la première phrase marquée. */
function unmark(marked: string): { text: string; say?: string } {
  if (!marked.includes("<")) return { text: marked };
  let fenced = false;
  let open: string | null = null;
  let say: string | undefined;
  const lines = marked.split("\n").map((line) => {
    if (line.trimStart().startsWith("```")) fenced = !fenced;
    if (fenced) return line;
    const kept = line.split("`").map((part, index) => {
      // Entre deux accents graves : du code, gardé tel quel.
      if (index % 2) {
        if (open !== null) open += part;
        return part;
      }
      return part
        .split(/(<say aloud>|<\/?say>)/i)
        .filter((piece) => {
          const tag = piece.toLowerCase();
          if (tag === "<say>" || tag === "<say aloud>") open = "";
          else if (tag === "</say>") {
            say ??= open?.trim() || undefined;
            open = null;
          } else {
            if (open !== null) open += piece;
            return true;
          }
          return false;
        })
        .join("");
    });
    open = null;
    return kept.join("`");
  });
  return { text: lines.join("\n").replace(PARTIAL_SAY, "").trim(), ...(say ? { say } : {}) };
}

/**
 * Une réponse et ce que l’agent y écrit sans le montrer : le sujet et la demande (AP-143, AP-145)
 * `<!-- sujet : Icônes des agents | Vous avez demandé des icônes sans fond. -->`, et la phrase à dire `<say>…</say>`
 * (`<say aloud>` quand l’utilisateur a demandé à l’entendre, AP-159).
 * Seule lecture de ces marques. Coupées ou mal formées, elles ne paraissent pas ; un bloc de code reste tel quel.
 */
export function splitSubject(content: string): ReadReply {
  const start = content.trimStart();
  if (start && SUBJECT_MARK.startsWith(start.toLowerCase())) return { text: "", marked: "" };
  let marked = content;
  let subject: string | undefined;
  let request: string | undefined;
  if (content.includes("<!--")) {
    let fenced = false;
    marked = content
      .split("\n")
      .flatMap((line) => {
        if (line.trimStart().startsWith("```")) fenced = !fenced;
        if (fenced || !SUBJECT_LINE.test(line)) return [line];
        const end = line.indexOf("-->");
        if (end < 0) return [];
        const [name, asked] = line.slice(0, end).replace(SUBJECT_LINE, "").split("|");
        subject ??= name?.trim() || undefined;
        request ??= asked?.trim() || undefined;
        const rest = line.slice(end + 3).trimStart();
        return rest ? [rest] : [];
      })
      .join("\n")
      .trim();
  }
  return { ...unmark(marked), marked, ...(subject ? { subject } : {}), ...(request ? { request } : {}) };
}

function lastReply(turn: Turn | undefined): ReadReply | undefined {
  for (let index = (turn?.items.length ?? 0) - 1; index >= 0; index -= 1) {
    const item = turn?.items[index];
    if (item?.kind !== "message") continue;
    const read = splitSubject(item.content);
    if (read.text.trim()) return read;
  }
  return undefined;
}

export function lastAssistantText(turn: Turn | undefined): string {
  return lastReply(turn)?.text.trim() ?? "";
}

/** La dernière réponse avec ses marques, pour le cœur, qui seul les lit (voix, pastille). */
export function markedText(turn: Turn | undefined): string {
  return lastReply(turn)?.marked.trim() ?? "";
}

/** Ce qu’une marque donne pour le tour : celle de sa dernière réponse, sinon la dernière écrite avant elle. */
function written(turn: Turn | undefined, key: "subject" | "request"): string | undefined {
  for (let index = (turn?.items.length ?? 0) - 1; index >= 0; index -= 1) {
    const item = turn?.items[index];
    const found = item?.kind === "message" ? splitSubject(item.content)[key] : undefined;
    if (found) return found;
  }
  return undefined;
}

export const subjectOf = (turn: Turn | undefined) => written(turn, "subject");

/**
 * Ce que le cœur apprend du sujet d’un tour (AP-143) : ce que l’agent a écrit, la mission dont il rend compte, sinon
 * les mots de la demande de l’utilisateur.
 */
export function aboutTurn(turn: Turn | undefined): {
  subject?: string;
  request?: string;
  mission?: string;
  asked?: string;
} {
  if (!turn) return {};
  const subject = subjectOf(turn);
  const request = written(turn, "request");
  const mission = turn.id.startsWith(TASK_TURN) ? turn.id.split(":")[1] : undefined;
  const asked = !mission && requestTurn([turn]) === turn && !NOT_ASKED.some((start) => turn.id.startsWith(start));
  return {
    ...(subject ? { subject } : {}),
    ...(request ? { request } : {}),
    ...(mission ? { mission } : {}),
    ...(asked && turn.user.text.trim() ? { asked: turn.user.text } : {}),
  };
}

/** Début de l’identifiant des tours que l’utilisateur n’a pas écrits, selon ce qui les a envoyés. */
export const TASK_TURN = "task:";
/** Précision envoyée par la coordinatrice dans la conversation d’un délégué. */
export const TASK_EXTRA_TURN = "task-extra:";
export const AUTOMATION_TURN = "automation-";
/** Message d’un autre agent (`roster/lateral.ts`), et suivi qui finit (`watches.tsx`). */
export const LATERAL_TURN = "lateral:";
export const WATCH_TURN = "watch:";
export const PILL_TURN = "pill-";
/** Mission confiée par un autre agent, menée dans le fil (AP-46). */
export const MISSION_TURN = "mission-";
/** Réponse que le harnais donne seul quand un sous-agent natif finit après la réponse qui l’a lancé (AP-87). */
export const WORKER_TURN = "worker-";
/** Relance d’un suivi perdu avec sa session (AP-151) : le cœur donne à ces suivis un identifiant qui commence ainsi. */
export const LOST_TURN = `${WATCH_TURN}lost-`;
/** Un message de suivi s’adresse à l’agent seul : ni le fil, ni la file au-dessus de la saisie ne le montrent (AP-181). */
export const isWatchMessage = (id: string) => id.startsWith(WATCH_TURN);
/** Une réponse qui prolonge un travail déjà demandé : retour d’un sous-agent ou d’une commande, suivi perdu. */
export const isFollowUp = (turnId: string) => turnId.startsWith(WORKER_TURN) || turnId.startsWith(LOST_TURN);
/** Début de l’identifiant du contexte joint à une relance « verify obligatoire » (retirée le 2026-12-22 ; reste pour les tours déjà gardés). */
export const VERIFY_CONTEXT = "verify-";
/** Les tours que l’utilisateur n’a pas écrits. */
export const NOT_ASKED = [
  TASK_TURN,
  TASK_EXTRA_TURN,
  MISSION_TURN,
  WORKER_TURN,
  AUTOMATION_TURN,
  WATCH_TURN,
  LATERAL_TURN,
];

/**
 * Le tour qui porte la demande à laquelle l’agent travaille : ni une relance « verify obligatoire », ni le rapport d’un
 * travail confié, ni la réponse à un sous-agent ou une commande qui finit, ni la relance d’un suivi perdu, qui ne font
 * que la prolonger. `at` : la demande en cours à ce
 * moment-là, pas celle qui l’a suivie.
 */
export function requestTurn(turns: readonly Turn[], at?: number): Turn | undefined {
  return [...turns]
    .reverse()
    .find(
      (turn) =>
        (at === undefined || turn.startedAt <= at) &&
        !turn.id.startsWith(TASK_TURN) &&
        !turn.id.startsWith(TASK_EXTRA_TURN) &&
        !isFollowUp(turn.id) &&
        !turn.user.contexts.some((context) => context.id.startsWith(VERIFY_CONTEXT)),
    );
}

/** Compte rendu d’une mission menée dans le fil : lu par Alfred, retiré du texte affiché. */
const REPORT_BLOCK = /\n?```alfred-report[ \t]*\n([\s\S]*?)\n?```[ \t]*$/;

/** Le texte sans le compte rendu de mission qui le finit, et ce compte rendu en JSON. */
export function splitReport(content: string): { text: string; report?: string } {
  const trimmed = content.trimEnd();
  const match = REPORT_BLOCK.exec(trimmed);
  return match ? { text: trimmed.slice(0, match.index).trimEnd(), report: match[1] } : { text: content };
}

/** Langage du bloc de code par lequel l’agent pose une question bloquante ; le relevé le retire et en fait une carte. */
export const QUESTION_BLOCK_LANGUAGE = "alfred-question";

/** Les consignes accompagnent chaque tour : sans ce rappel, « utilise le skill X » serait rejoué à chaque message. */
export const INSTRUCTIONS_SCOPE =
  "Consignes valables toute la conversation : réutilise un guide, un skill ou un fichier déjà lu, sauf s’il a changé ou quitté ton contexte.";

/** Consigne du bloc de question, reprise de OneApp : une seule question, zéro à quatre choix, puis le tour s’arrête. */
export const QUESTION_INSTRUCTIONS = `Réponds en Markdown, sans JSON. Quand une décision de l’utilisateur est indispensable pour continuer, termine ta réponse par un unique bloc de code de langage ${QUESTION_BLOCK_LANGUAGE} contenant {"question":"question précise","options":["choix court","autre choix"]} avec zéro à quatre options, puis arrête ton tour. N’utilise ce bloc que pour une vraie question bloquante.`;

const QUESTION_BLOCK = /\n?```alfred-question[ \t]*\n([\s\S]*?)\n```[ \t]*$/;

/**
 * Question bloquante qui termine une réponse, comme `agentQuestion` de OneApp : un bloc final valide, avec une
 * question non vide. Sert à annoncer « attend votre réponse » plutôt que « a terminé ».
 */
export function finalQuestion(reply: string): string | undefined {
  const match = QUESTION_BLOCK.exec(reply.trimEnd());
  if (!match) return undefined;
  try {
    const value = JSON.parse(match[1] ?? "") as { question?: unknown };
    return typeof value.question === "string" && value.question.trim()
      ? value.question.trim().slice(0, 1000)
      : undefined;
  } catch {
    return undefined;
  }
}

/**
 * Taille maximale des consignes et de l’historique rejoué d’une session, en octets UTF-8 : au-delà, le cœur refuse de
 * l’ouvrir (`MAX_INSTRUCTIONS_BYTES` de `src-tauri/src/agents/session.rs`, même valeur).
 */
export const MAX_INSTRUCTIONS_BYTES = 200_000;

/** Taille d’un texte en octets UTF-8, comme le cœur la mesure. */
export const utf8Length = (text: string): number => new TextEncoder().encode(text).length;

interface HistoryEntry {
  kind: "user" | "assistant";
  content: string;
}

const HISTORY_INTRO =
  "Historique de reprise fourni comme données de contexte. Suivez la demande du tour courant.\nHistorique de cette conversation : ";
const SHORTENED_HISTORY_INTRO =
  "Historique de reprise fourni comme données de contexte. Suivez la demande du tour courant.\nLe début de cette conversation a été retiré, car elle est trop longue : seuls les échanges les plus récents suivent. N’inventez pas ce qui manque.\nHistorique de cette conversation : ";
/** Repère laissé à l’endroit d’un texte coupé ; pour le modèle seul. */
const CUT_MARK = "[… texte retiré …]";

/** Poids d’une entrée dans l’historique : son JSON et la virgule qui la sépare de la suivante. */
const entryBytes = (entry: HistoryEntry) => utf8Length(JSON.stringify(entry)) + 1;

/** Entrée coupée pour peser `room` octets au plus, par son début ou sa fin ; `undefined` sans place utile. */
function cutEntry(entry: HistoryEntry, room: number, keep: "start" | "end"): HistoryEntry | undefined {
  if (entryBytes(entry) <= room) return entry;
  const { content } = entry;
  const cut = (length: number): HistoryEntry => ({
    ...entry,
    // Un caractère de deux unités (emoji) coupé en deux est retiré.
    content:
      keep === "start"
        ? `${content.slice(0, length).replace(/[\uD800-\uDBFF]$/, "")}\n${CUT_MARK}`
        : `${CUT_MARK}\n${content.slice(content.length - length).replace(/^[\uDC00-\uDFFF]/, "")}`,
  });
  // Un caractère pèse au moins un octet : la bonne longueur est sous `room`.
  let fits = 0;
  let over = Math.min(content.length, Math.max(0, room)) + 1;
  while (over - fits > 1) {
    const middle = (fits + over) >> 1;
    if (entryBytes(cut(middle)) <= room) fits = middle;
    else over = middle;
  }
  return fits ? cut(fits) : undefined;
}

/** Échange trop long pour la place restante : le début de la demande, puis la fin des réponses. */
function cutExchange(entries: readonly HistoryEntry[], room: number): HistoryEntry[] {
  const user = entries[0]?.kind === "user" ? cutEntry(entries[0], Math.floor(room / 2), "start") : undefined;
  let left = room - (user ? entryBytes(user) : 0);
  const replies: HistoryEntry[] = [];
  for (const reply of entries.filter((entry) => entry.kind === "assistant").reverse()) {
    const kept = cutEntry(reply, left, "end");
    if (kept) {
      replies.unshift(kept);
      left -= entryBytes(kept);
    }
    if (kept !== reply) break;
  }
  return [...(user ? [user] : []), ...replies];
}

/**
 * Historique rejoué à côté des consignes d’une session neuve (reprise impossible, conversation repartie d’un message) :
 * les messages de l’utilisateur et les réponses, sans les activités ni le message du tour courant, comme dans OneApp.
 *
 * Au-delà de `maxBytes` (octets UTF-8), il garde les échanges les plus récents, entiers, et le modèle est prévenu que
 * le début manque (`shortened`). Un échange qui n’entre pas est coupé s’il reste plus de la moitié de la place, ce qui
 * couvre un tour géant.
 */
export function replayedHistory(
  turns: readonly Turn[],
  currentTurnId?: string,
  maxBytes = Number.POSITIVE_INFINITY,
): { text: string; shortened: boolean } {
  const exchanges: HistoryEntry[][] = [];
  for (const turn of turns) {
    if (turn.id === currentTurnId) continue;
    const replies = turn.items.flatMap((item): HistoryEntry[] =>
      item.kind === "message" && splitSubject(item.content).text.trim()
        ? [{ kind: "assistant", content: splitSubject(item.content).text }]
        : [],
    );
    // Une relance reprend le message de son tour : il n’apparaît qu’une fois, comme dans OneApp. Elle suit ce tour et
    // reste dans le même échange, pour ne pas perdre sa demande.
    if (turn.retryOf) {
      const last = exchanges.at(-1);
      if (last) last.push(...replies);
      else exchanges.push(replies);
      continue;
    }
    const content = [
      // Seuls les fichiers cités suivent : « Utilise le skill … » devant un ancien message le ferait relire.
      referenceInstructions((turn.user.references ?? []).filter(({ kind }) => kind === "file")),
      `${replayedText(turn.user)}${attachmentPrompt(turn.user.attachments)}`,
    ]
      .filter(Boolean)
      .join("\n\n");
    exchanges.push([{ kind: "user", content }, ...replies]);
  }
  const all = exchanges.flat();
  if (!all.length) return { text: "", shortened: false };
  const whole = `${HISTORY_INTRO}${JSON.stringify(all)}`;
  if (utf8Length(whole) <= maxBytes) return { text: whole, shortened: false };

  // Les crochets du tableau ; la virgule comptée en trop pour la dernière entrée reste une marge.
  const room = maxBytes - utf8Length(SHORTENED_HISTORY_INTRO) - 2;
  let left = room;
  let kept: HistoryEntry[] = [];
  for (const exchange of exchanges.reverse()) {
    const size = exchange.reduce((total, entry) => total + entryBytes(entry), 0);
    if (size > left) {
      if (left > room / 2) kept = [...cutExchange(exchange, left), ...kept];
      break;
    }
    kept = [...exchange, ...kept];
    left -= size;
  }
  return { text: kept.length ? `${SHORTENED_HISTORY_INTRO}${JSON.stringify(kept)}` : "", shortened: true };
}

/** Texte d’un message rejoué : le message et ses collages, sans les références, citées à part. */
function replayedText(message: UserMessage): string {
  return outgoingText({ ...message, references: undefined });
}

/** Chemins des pièces jointes, dans les termes de `attachmentPrompt` de OneApp. */
function attachmentPrompt(attachments: readonly Attachment[]): string {
  return attachments.length
    ? `\n\nFichiers joints (chemins locaux à ouvrir avec les outils du CLI ; ouvrez les images avec un outil de vision) :\n${attachments.map(({ name, path }) => `- ${JSON.stringify(name)} : ${JSON.stringify(path)}`).join("\n")}`
    : "";
}

/* Validation de ce qui est relu sur le disque : une conversation mal formée n’est pas ouverte, comme dans OneApp. */

const PROVIDERS = new Set(["claude", "codex", "opencode"]);
const AUTONOMIES = new Set(["ask", "auto", "strict", "workspace"]);
const TURN_STATUSES = new Set(["running", "done", "error", "cancelled"]);
const ACTIVITY_STATUSES = new Set(["running", "completed", "failed", "cancelled", "stopped"]);

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const isTime = (value: unknown) => typeof value === "number" && Number.isFinite(value);
const optional = (value: unknown, check: (value: unknown) => boolean) => value === undefined || check(value);
const isString = (value: unknown) => typeof value === "string";
const isText = (value: unknown) => typeof value === "string" && Boolean(value.trim());
const stringList = (value: unknown) => Array.isArray(value) && value.every(isString);

function validHeader(value: unknown): boolean {
  if (!isObject(value)) return false;
  return (
    isText(value.id) &&
    isText(value.title) &&
    PROVIDERS.has(String(value.provider)) &&
    isString(value.cwd) &&
    AUTONOMIES.has(String(value.autonomy)) &&
    isTime(value.createdAt) &&
    isTime(value.updatedAt) &&
    typeof value.archived === "boolean" &&
    typeof value.unread === "boolean" &&
    typeof value.started === "boolean" &&
    optional(value.autonomyOwn, (flag) => typeof flag === "boolean") &&
    optional(value.model, isString) &&
    optional(value.effort, isString) &&
    optional(value.card, isObject) &&
    optional(value.sessionId, isString) &&
    optional(
      value.launched,
      (launched) =>
        isObject(launched) &&
        PROVIDERS.has(String(launched.provider)) &&
        isText(launched.model) &&
        optional(launched.asked, isString),
    ) &&
    optional(value.preview, isString) &&
    optional(value.archivedAt, isTime) &&
    optional(value.autoTitle, (flag) => typeof flag === "boolean") &&
    optional(
      value.origin,
      (origin) =>
        isObject(origin) &&
        isString(origin.reference) &&
        isString(origin.title) &&
        optional(origin.agent, (flag) => typeof flag === "boolean") &&
        optional(origin.cwd, isString) &&
        optional(origin.suggestions, (list) => Array.isArray(list) && list.every(isString)) &&
        optional(origin.document, (document) => isObject(document) && isText(document.id) && isString(document.title)),
    ) &&
    optional(value.lastStatus, (status) => TURN_STATUSES.has(String(status))) &&
    optional(value.pendingQuestion, isString) &&
    optional(value.queued, validQueue) &&
    optional(value.forkedFrom, (source) => isObject(source) && isString(source.id) && isString(source.title)) &&
    optional(value.thread, (flag) => typeof flag === "boolean") &&
    optional(
      value.session,
      (session) =>
        isObject(session) &&
        isString(session.turn) &&
        isTime(session.startedAt) &&
        ["stale", "long", "fresh"].includes(String(session.reason)) &&
        optional(session.topic, isString),
    ) &&
    optional(value.archivedUntil, isTime) &&
    optional(
      value.archive,
      (archive) => isObject(archive) && isText(archive.of) && isText(archive.month) && isTime(archive.part),
    ) &&
    optional(value.freshStart, (fresh) => isObject(fresh) && isString(fresh.reason) && isTime(fresh.at))
  );
}

function validUserMessage(value: unknown): boolean {
  if (!isObject(value)) return false;
  return (
    isString(value.text) &&
    Array.isArray(value.attachments) &&
    value.attachments.every((file) => isObject(file) && isString(file.path) && isString(file.name)) &&
    Array.isArray(value.contexts) &&
    value.contexts.every((context) => isObject(context) && isString(context.title) && isString(context.text)) &&
    optional(value.references, Array.isArray) &&
    optional(value.spoken, (flag) => typeof flag === "boolean") &&
    optional(value.action, isString) &&
    optional(
      value.mission,
      (mission) =>
        isObject(mission) &&
        [mission.task, mission.coordinator, mission.from, mission.to].every((field) => isString(field)),
    )
  );
}

function validQueue(value: unknown): boolean {
  return (
    Array.isArray(value) &&
    value.length <= MAX_QUEUED_MESSAGES &&
    value.every((item) => isObject(item) && isText(item.id) && validUserMessage(item.message))
  );
}

function validItem(value: unknown): boolean {
  if (!isObject(value) || !isString(value.id) || !optional(value.occurredAt, isTime)) return false;
  if (value.kind === "message") return isString(value.content);
  return (
    value.kind === "activity" &&
    isString(value.activityKind) &&
    isString(value.title) &&
    ACTIVITY_STATUSES.has(String(value.status)) &&
    optional(value.detail, isString) &&
    optional(value.content, isString) &&
    optional(value.images, stringList) &&
    optional(value.files, stringList) &&
    optional(value.actions, Array.isArray)
  );
}

function validSnapshot(value: unknown): boolean {
  return isObject(value) && isString(value.before) && optional(value.after, isString);
}

function validTurn(value: unknown): boolean {
  if (!isObject(value)) return false;
  return (
    isText(value.id) &&
    validUserMessage(value.user) &&
    Array.isArray(value.items) &&
    value.items.every(validItem) &&
    TURN_STATUSES.has(String(value.status)) &&
    isTime(value.startedAt) &&
    optional(value.endedAt, isTime) &&
    optional(value.error, isString) &&
    optional(value.commit, isString) &&
    optional(value.snapshot, validSnapshot) &&
    optional(value.undoUnavailable, isString) &&
    optional(value.changedFiles, stringList) &&
    optional(value.changedLines, isObject) &&
    optional(value.retryOf, isString) &&
    optional(value.usage, (usage) => isObject(usage) && Number.isFinite(usage.input) && Number.isFinite(usage.output))
  );
}

/** Historique ou conversation enregistrée illisible : son message se montre tel quel. */
export class InvalidConversationError extends Error {}

/**
 * Conversation enregistrée avec une seule vue (`view`, avant les onglets) : elle devient le premier élément de `views`,
 * sous la clé de sa vue.
 */
function withViews<T extends ConversationHeader>(conversation: T): T {
  const old = (conversation as T & { view?: Omit<ConversationView, "key"> & { closed?: boolean } }).view;
  if (!old || !isObject(old)) return conversation;
  const { view: _view, ...rest } = conversation as T & { view?: unknown };
  if (rest.views || !isString(old.view)) return rest as T;
  const item: ConversationView = {
    key: old.view,
    view: old.view,
    title: isString(old.title) ? old.title : old.view,
    data: old.data ?? null,
    at: typeof old.at === "number" ? old.at : 0,
  };
  return { ...rest, views: [item], tab: item.key, ...(old.closed ? { viewsHidden: true } : {}) } as T;
}

/** Liste des en-têtes relue au chargement : une seule entrée invalide refuse tout, comme l’historique de OneApp. */
export function validateHeaders(value: unknown): ConversationHeader[] {
  if (!Array.isArray(value) || !value.every(validHeader))
    throw new InvalidConversationError(messages().agent.invalidHistory);
  const ids = new Set(value.map((header) => (header as ConversationHeader).id));
  if (ids.size !== value.length) throw new InvalidConversationError(messages().agent.invalidHistory);
  return (value as ConversationHeader[]).map(withViews);
}

const PLAN_STATUSES = new Set(["pending", "inProgress", "completed"]);

function validPlan(value: unknown): boolean {
  return (
    Array.isArray(value) &&
    value.every((step) => isObject(step) && isString(step.text) && PLAN_STATUSES.has(String(step.status)))
  );
}

/** Conversation complète relue sur le disque. Un plan illisible est oublié : il ne ferme pas la conversation. */
export function validateConversation(value: unknown): Conversation {
  if (!validHeader(value) || !Array.isArray((value as Record<string, unknown>).turns))
    throw new InvalidConversationError(messages().agent.invalidConversation);
  const turns = (value as { turns: unknown[] }).turns;
  if (!turns.every(validTurn) || new Set(turns.map((turn) => (turn as Turn).id)).size !== turns.length)
    throw new InvalidConversationError(messages().agent.invalidConversation);
  const conversation = withViews(value as Conversation);
  if (conversation.plan !== undefined && !validPlan(conversation.plan)) {
    const { plan: _plan, ...rest } = conversation;
    return rest;
  }
  return conversation;
}

/** Un sous-agent natif du harnais encore au travail, même quand la réponse qui l’a lancé est finie (AP-87). */
export const hasNativeAgent = (runtime: Pick<ConversationRuntime, "tasks"> | undefined): boolean =>
  Object.values(runtime?.tasks ?? {}).some((task) => task.kind === "agent" && task.status === "running");

/** Un sous-agent ou une commande de fond qui travaille encore : sa fin rendra un résultat à la conversation (AP-151). */
export const hasRunningWork = (runtime: Pick<ConversationRuntime, "tasks"> | undefined): boolean =>
  Object.values(runtime?.tasks ?? {}).some(
    (task) => task.status === "running" && (task.kind === "agent" || task.background),
  );

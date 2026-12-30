/**
 * Pastille d’Alfred (AP-2 à AP-5, `docs/agents-et-pastille.md`) : l’état vit dans le cœur (`src-tauri/src/pill`), les
 * fenêtres de la pastille et du calque l’affichent (`pill.state`, événement `pill:state`) et lui disent ce que fait
 * l’utilisateur. Le raccourci global et le micro sont tenus par le cœur : une fenêtre qui charge encore ne perd rien.
 */
import type { CompanionArea, CompanionPlace, CompanionSheet } from "socle-ui";
import { invoke, onNativeEvent } from "../../lib/native";

export interface PillStatus {
  label: string;
  tone?: "neutral" | "info" | "success" | "warning" | "danger";
}

/** Un fichier montré tel quel (`viewer.rs`). Sans `kind` : la grande vue ne sait pas le montrer, elle montre sa fiche. */
export interface PillFile {
  path: string;
  kind?:
    | "image"
    | "pdf"
    | "markdown"
    | "text"
    | "code"
    | "table"
    | "html"
    | "word"
    | "sheet"
    | "deck"
    | "audio"
    | "video";
  /** En octets. */
  size?: number;
}

export interface PillShow {
  /** Titre de la fenêtre. */
  label: string;
  /** Petite ligne sous le titre : ce que les champs ne disent pas (AP-90, AP-124). */
  caption?: string;
  fields?: { label: string; value: string }[];
  /** Du Markdown, ou un mail tel quel. Vide si `image` est donnée. */
  body: string;
  /** Dossier du fichier montré : ses images s’y cherchent. */
  base?: string;
  /** Image à juger, par son chemin complet : une maquette, une capture (AP-57). */
  image?: string;
  /** Titre de la maquette que montre l’image. */
  mockup?: string;
  /** Fichier montré tel quel ; la fenêtre ne lit jamais ce chemin elle-même. */
  file?: PillFile;
  marks?: { text: string; source?: string }[];
  sources?: string[];
  /** Ce qu’Alfred raconte devant lui (AP-129). Où il en est : `PillView.preview.tale`. */
  say?: string[];
  action?: { label: string; irreversible?: boolean; done?: string };
}

export interface PillItem {
  id: string;
  title: string;
  detail?: string;
  status?: PillStatus;
  show?: PillShow;
}

export interface PillQuestion {
  /** La réponse entière qui finit par cette question, quand elle en dit plus (AP-150). */
  full?: string;
  id: string;
  conversation: string;
  agent: string;
  context?: string;
  question: string;
  items: PillItem[];
  /** Les contenus se lisent ensemble, côte à côte ; sinon l’un après l’autre (AP-90). */
  together?: boolean;
  choices: { id: string; label: string; description?: string }[];
  actions: { id: string; label: string; primary?: boolean }[];
  /** L’objet de la demande : il dépasse de la bulle, et son genre est le geste joué au oui (AP-104). */
  sheet?: CompanionSheet;
  /** Carte d’accord d’Alfred doublée dans la pastille (AP-5). */
  approval?: { id: string; detail: string; options: { id: string; kind: "allow" | "allowAlways" | "deny" }[] };
  askedAt: number;
  /** De quoi elle parle, et la demande en une phrase (AP-145). */
  subject?: string;
  request?: string;
  /** Ce qui se juge tient dans la carte agrandie, ou demande la grande vue. */
  room?: "card" | "full";
  /** La note écrite, gardée tant que la réponse n’est pas arrivée. */
  note?: string;
  /** L’envoi de la réponse a échoué. */
  problem?: string;
}

/** La suite d’une réunion à choisir (AP-147). */
export interface PillSuite {
  meeting: string;
  title: string;
  createdAt?: number;
  durationMs: number;
  /** Les personnes nommées, sans l’utilisateur. */
  people: string[];
  summary: string;
  decisions: string[];
  actions: { owner: string; task: string }[];
  rows: {
    id: string;
    text: string;
    detail: string;
    time?: string;
    lines: { by: string; text: string }[];
    checked: boolean;
  }[];
}

/** Une nouvelle : un compte rendu, une réponse longue ou une panne. */
export interface PillReport {
  /** Son numéro (« news:12 ») : la cloche et la pile parlent de la même. */
  id: string;
  /** Quand, en millisecondes depuis l’époque. */
  at: number;
  conversation: string;
  text: string;
  title?: string;
  /** De quoi elle parle (AP-143) : elle se relie ainsi à sa demande. */
  subject?: string;
  agent?: { id: string; name: string; icon?: string };
  /** Le travail n’a pas pu se faire : `text` en est la cause (AP-63). */
  failed?: boolean;
  /** Il finit par une question. */
  asks?: boolean;
  /** Le contenu annoncé, que « Lire ici » montre en grand (AP-113). */
  content?: string;
  /** La phrase dite, sinon celle que la barre montre (AP-145). */
  say?: string;
  /** Sa carte est celle de la suite d’une réunion (AP-147). */
  suite?: PillSuite;
}

/** Ce que porte le contenu d’une nouvelle : un mail, une image, un fichier. */
export interface PillLine {
  id: string;
  title: string;
  detail?: string;
  image?: string;
  file?: PillFile;
}

/** Une carte de la pile (AP-130) : une question, ou une nouvelle. */
export type PillNotice =
  | { card: "question"; question: PillQuestion }
  | ({
      card: "news";
      lines?: PillLine[];
      /** « À retrouver » (AP-167) : elle n’attend rien, l’icône ne la compte pas. */
      seen?: boolean;
      /** Son contenu a déjà été montré. */
      opened?: boolean;
    } & PillReport);

/** La pile ouverte. */
export interface PillStack {
  /** Carte de devant. */
  front?: string;
  /** Toutes les cartes, une ligne chacune. */
  list: boolean;
  /** L’agent dont la carte prend la place de la pile. */
  agent?: string;
  /** La fenêtre a le clavier. */
  keys: boolean;
  /** Ce qui vient d’être copié (« carte », ou « carte\nfichier »), un instant. */
  copied?: string;
}

export type PillPhase =
  | { kind: "closed" }
  | { kind: "listening" }
  | { kind: "typing"; change?: [string, string] }
  | { kind: "thinking" }
  | { kind: "reply"; text: string; subject?: string }
  /** Une nouvelle, dite en une phrase ; elle attend ensuite dans la pile (AP-130). */
  | ({ kind: "report" } & PillReport)
  | { kind: "failed"; message: string; conversation?: string }
  /** Conversation vocale continue (AP-12) : `text` est l’entendu (réflexion), le dit (voix), le non-dit (écoute, AP-72). */
  /** Répondre en réunion (AP-13) : recherche, bulle question et réponse, voix, fait ou panne. */
  | {
      kind: "meeting";
      stage: MeetingStage;
      question?: string;
      /** La réponse telle qu’elle sera dite, annonce « Ici Alfred. » comprise. */
      answer?: string;
      /** Refus ou panne : la carte reste, le texte toujours lisible. */
      message?: string;
      conversation?: string;
    }
  | { kind: "confirmed"; message?: string; undo?: { id: string; expiresAt: number; waits?: boolean } };

export type MeetingStage = "searching" | "ready" | "speaking" | "done" | "failed";

/** Le récit devant le contenu montré (AP-129) : ses mots, ce qui est déjà dit, le temps qu’il reste en secondes. */
export interface PillTale {
  text: string;
  said: number;
  lasts: number;
  state: "waiting" | "speaking" | "paused" | "done";
  /** La voix est coupée : les mots avancent seuls. */
  muted: boolean;
  /** Le nom de sa voix, quand ce n’est pas la voix principale (AP-169). */
  voice?: string;
  /** Cette voix n’a pas pu servir : une autre parle. */
  voiceFailed?: boolean;
}

/** Ce que le cœur veut du son ou de la vidéo de devant (AP-179). Un autre `token` rejoue la demande d’un instant. */
export interface PillMedia {
  playing: boolean;
  serial: number;
  seek?: { at: number; token: number };
}

export interface PillView {
  phase: PillPhase;
  question: PillQuestion | null;
  /** Questions qui attendent derrière celle affichée. */
  pending: number;
  /** `page` : la page de devant d’un document seul, une fois ouvert. */
  preview: { question: string; item: string; page?: number; tale?: PillTale; media?: PillMedia } | null;
  /** La demande à laquelle Alfred répond, si elle tient dans une carte. */
  asked?: string;
  /**
   * Les mots de la demande en cours, tant qu’elle attend sa réponse (AP-91). `agent` : l’agent qui l’a reçue, seulement
   * quand l’aiguilleur la confie seul ou après une correction ; absent, Alfred s’en occupe. `told` : déjà annoncé.
   */
  sent?: { text: string; agent?: string; told?: boolean };
  /** Alfred a pris la demande et y réfléchit. Absent pendant que Laya lit, ou quand un autre agent l’a (AP-120). */
  thinks?: boolean;
  /** Étape en cours du plan de l’agent, pendant qu’il réfléchit (« 2/4 · Écrire la page »). */
  plan?: string;
  /** « J’ouvre le micro », « J’écoute la réunion » ou « L’écoute n’a pas démarré », à dire maintenant. */
  hearing?: string;
  /** La réunion qui s’enregistre : son signe reste à l’écran du premier au dernier moment. */
  recording?: { meeting: string; title: string; phase: "opening" | "on" | "muted" };
  /** La réunion montrée en grand, au centre de l’écran. */
  meeting?: { id: string; view: "transcript" | "summary" };
  /** Raccourci qui a ouvert la dictée, forme de socle-ui (« Alt+Space »), vide s’il est coupé. */
  shortcut: string;
  /** Dictée mains libres (AP-34) : le micro reste ouvert sans tenir la touche. */
  handsFree?: boolean;
  /** La ligne des agents est ouverte. */
  agents?: boolean;
  /** Le pointeur attend sur l’icône : la pastille dit ce que fait Alfred. */
  hover?: boolean;
  /** Le message se lit en entier, dans une bulle. */
  opened?: boolean;
  /** Le oui à cette question a pris effet : son geste se joue (AP-104). */
  done?: { id: string; text?: string };
  /** Les cartes de la pile (AP-130) : ce qui attend, puis ce qui se retrouve (AP-167). */
  cards: PillNotice[];
  /** Combien attendent : le nombre sur l’icône. */
  awaiting: number;
  /** Les accords fermés d’une croix : la carte de leur agent les montre encore (AP-145). */
  putAway?: PillQuestion[];
  /** Toutes les questions qui attendent encore, montrées ou non à cet instant (AP-182). */
  asking?: string[];
  /** La pile est ouverte. */
  stack?: PillStack;
  /** Questions `ask_user` en attente : le menu de gauche les compte par agent, le panneau de l’agent les nomme. */
  waiting?: { id: string; conversation: string; question: string }[];
}

export const CLOSED_VIEW: PillView = {
  phase: { kind: "closed" },
  question: null,
  pending: 0,
  preview: null,
  shortcut: "",
  cards: [],
  awaiting: 0,
};

export const readPill = () => invoke<PillView>("pill.state");
export const onPillState = (handler: (view: PillView) => void) =>
  onNativeEvent("pill:state", (payload) => handler(payload as PillView));

/** Ce qui coupe la voix d’Alfred (AP-89) : un appel, le micro pris par une autre app, du son qui sort des haut-parleurs. */
export type Hush = "call" | "mic" | "sound";
export const readMuted = () => invoke<{ reason: Hush | null }>("voice.muted");
export const onMuted = (handler: (reason: Hush | null) => void) =>
  onNativeEvent("voice:muted", (payload) => handler((payload as { reason: Hush | null }).reason));

/** Cette fenêtre a perdu des événements du cœur, l’état de la pastille peut-être compris. */
export const onPillLag = (handler: () => void) => onNativeEvent("events:lagged", handler);

/** Où est l’icône d’Alfred dans la fenêtre (AP-103). `visible` : la fenêtre est à l’écran, ses animations se voient. */
export type PillPlace = CompanionPlace & { visible: boolean };
export const readPlace = () => invoke<PillPlace | null>("pill.place");
export const onPlace = (handler: (place: PillPlace) => void) =>
  onNativeEvent("pill:place", (payload) => handler(payload as PillPlace));
/** La souris a quitté ces zones, ou y revient : la fenêtre laisse alors passer les clics et ne la voit plus. */
export const onPointer = (handler: (away: boolean) => void) =>
  onNativeEvent("pill:pointer", (payload) => handler((payload as { away: boolean }).away));
/** Où la souris agit ; ailleurs, les clics traversent la fenêtre. */
export const setAreas = (areas: readonly CompanionArea[]) => invoke<void>("pill.areas", { areas });
/** La pastille s’est repliée : le cœur cache la fenêtre. */
export const pillRests = () => invoke<void>("pill.rest");
/** La grande vue a dessiné `content` : le fond flou de la fenêtre monte, clair ou sombre, et ce contenu est lu. */
export const sayDrawn = (dark: boolean, content?: string) =>
  invoke<void>("pill.drawn", { dark, ...(content ? { content } : {}) });
/** Pourquoi la grande vue ne montre rien : erreur de rendu, contenu absent de la vue du cœur, état illisible. */
export type Undrawn = "render" | "empty" | "state";
/** Rien à montrer : le cœur ferme la vue et le dit. `place` : des lieux du code, jamais un texte. */
export const sayUndrawn = (cause: Undrawn, place = "") => invoke<void>("pill.undrawn", { cause, place });
/** L’accent de l’espace, pour l’anneau de l’icône. */
export const setIconAccent = (color: string | undefined) => invoke<void>("pill.accent", color ? { color } : {});
/** Clic sur Alfred : comme sur l’icône près de l’heure. */
export const pressIcon = () => invoke<void>("pill.icon");
/** Combien d’agents sont en ligne à côté de lui : le cœur leur trouve une place dans la barre (AP-126). */
export const setHomeAgents = (agents: number) => invoke<void>("pill.home", { agents });
/** Clic droit sur Alfred, dans la barre : le menu de son icône. */
export const openPillMenu = () => invoke<void>("pill.menu");
/** Un message d’une ligne s’ouvre en entier. */
export const readMessage = () => invoke<PillView>("pill.read");
export const dismissPill = () => invoke<PillView>("pill.dismiss");
/** « Fermer » d’un message ou d’une question : lui seul s’en va (AP-61). */
export const closeSurface = (surface: "message" | "question") => invoke<PillView>("pill.close", { surface });
export const submitText = (text: string) => invoke<PillView>("pill.submit", { text });
export const answerItem = (question: string, item: string) => invoke<PillView>("pill.answer", { question, item });
export const answerChoice = (question: string, choice: string) => invoke<PillView>("pill.answer", { question, choice });
export const answerAction = (question: string, action: string) => invoke<PillView>("pill.answer", { question, action });
/** Des mots écrits dans la carte : une réponse, ou ce qu’il faut changer à `item`. */
export const answerText = (question: string, text: string, item?: string) =>
  invoke<PillView>("pill.answer", { question, text, ...(item ? { item } : {}) });
/** L’accord pour l’action d’un contenu, donné dans sa carte (AP-104). */
export const approveItem = (question: string, item: string) => invoke<PillView>("pill.approve", { question, item });
/** Sans élément : le cœur met devant celui qui se lit d’abord. Vide : le texte de la question, en entier (AP-163). */
export const showItem = (question: string, item?: string) =>
  invoke<PillView>("pill.show", { question, ...(item === undefined ? {} : { item }) });
/** Ouvre un lien de la vue ; ouvert, la vue se ferme et la question attend toujours (AP-166). */
export const followPillLink = (url: string) => invoke<PillView>("pill.link", { url });
/** Un lien vers une vidéo ou un son du disque : il s’ouvre dans la grande vue (AP-179). */
export const openVideo = (href: string) => invoke<PillView>("pill.video", { href });
/** Où en est le lecteur de devant ; `serial` : la dernière demande du cœur qu’il a vue. */
export interface MediaReport {
  question: string;
  item: string;
  serial: number;
  playing?: boolean;
  position?: number;
  duration?: number;
  ended?: boolean;
  failed?: boolean;
}
export const reportMedia = (report: MediaReport) => invoke<PillView | null>("pill.media", { ...report });
/** Ferme les contenus montrés au centre ; une question qui attend encore garde sa carte. */
export const closePreview = () => invoke<PillView>("pill.preview", { action: "close" });
/** Montre une réunion en grand ; Échap la ferme, l’enregistrement continue. */
export const enlargeMeeting = (id: string) => invoke<PillView>("pill.meeting", { id });
export const reduceMeeting = () => invoke<PillView>("pill.meeting");
/** « Arrêter » de l’écoute. */
export const stopMeeting = () => invoke<unknown>("meetings.record.stop");
/** Met un autre contenu devant (AP-90). */
export const showInFront = (item: string) => invoke<PillView>("pill.preview", { action: "front", item });
/** Le document de devant est ouvert : ses pages, pour que « suivant » et « la 42 » les tournent. */
export const tellPages = (item: string, count: number) =>
  invoke<PillView>("pill.preview", { action: "pages", item, count });
/** Met une autre page du document devant. */
export const turnTo = (page: number) => invoke<PillView>("pill.preview", { action: "page", page });

/** Un fichier prêt à se montrer : son adresse et son type, ou son texte. `rough` : dessiné sans ses graphiques. */
export interface ReadyFile {
  src?: string;
  type?: string;
  text?: string;
  rough?: boolean;
}
/** Le fichier de devant, préparé par le cœur ; l’erreur est la raison à dire. */
export const prepareFile = (question: string, item: string) => invoke<ReadyFile>("pill.file", { question, item });
export type FileGesture = "open" | "reveal" | "copy";
export const onFile = (question: string, item: string, gesture: FileGesture) =>
  invoke<null>("pill.file", { question, item, gesture });
/** Ramène la carte d’une question en attente, même fermée par Échap. */
export const revealQuestion = (question: string) => invoke<PillView>("pill.reveal", { question });
/** La question n’attend plus ; l’agent n’est pas relancé. */
export const forgetQuestion = (question: string) => invoke<PillView>("pill.forget", { question });

/** La pile des notifications (AP-130, `src-tauri/src/pill/stack.rs`). */
const stack = (action: string, args: Record<string, unknown> = {}) =>
  invoke<PillView>("pill.stack", { action, ...args });
export const bringFront = (id: string) => stack("front", { id });
export const listStack = (open: boolean) => stack("list", { open });
/** Un clic sur un agent : sa carte. Un second la referme. */
export const chooseAgent = (id: string) => stack("agent", { id });
/** × : la question est traitée, la nouvelle est lue. */
export const closeCard = (id: string) => stack("close", { id });
/** Écartée pour de bon : l’agent apprend que sa question est fermée. Une carte, elle, range seulement (AP-150). */
export const discardCard = (id: string) => stack("discard", { id });
export const closeAllCards = () => stack("closeAll");
/** Un champ s’ouvre dans une carte : la fenêtre prend le clavier. */
export const writeInCard = () => stack("field");
/** Lues dans la cloche d’Alfred : par leur numéro, ou par le contenu qu’elles annoncent. */
export const readNews = (ids: readonly string[]) => stack("read", { ids });
/** Des mots pour un agent (`agent:<id>`) ou une conversation, sans passer par Alfred. */
export const tellAgent = (target: string, text: string) => stack("tell", { id: target, text });
/**
 * Dans le presse-papiers, par le cœur : la fenêtre n’a pas le clavier, le navigateur refuserait. `what` : la carte, ou
 * « carte\nfichier », dont l’icône dit « Copié » un instant (`stack.copied`).
 */
export const copyText = (text: string, what: string) => invoke<void>("pill.copy", { text, what });
export const copyFiles = (paths: readonly string[], what: string) => invoke<void>("pill.copy", { paths, what });
/** « Faire les 3 » : les lignes cochées partent, les autres sont écartées. */
export const followupAccept = (id: string, proposals: readonly string[]) =>
  invoke<void>("meetings.followup.accept", { id, proposals });
export const followupMail = (id: string) => invoke<void>("meetings.followup.mail", { id });
/** Dans l’application du système. */
export const openFile = (path: string) => invoke<void>("files.open", { path });
export const revealFile = (path: string) => invoke<void>("files.reveal", { path });
export const readPicture = (path: string) =>
  invoke<{ dataUrl: string }>("files.readImage", { path }).then(({ dataUrl }) => dataUrl);

export const undoAction = (id: string) => invoke<PillView>("pill.undo", { id });
export const openConversation = (conversation?: string) =>
  invoke<PillView>("pill.open", conversation ? { conversation } : {});

/**
 * « Ouvrir » une annonce : son contenu, en grand (AP-113). Sans contenu, la conversation. Avec un contenu qui n’est plus
 * gardé : la conversation si elle est donnée (la cloche, dans l’application), sinon le texte de la carte (AP-149).
 */
export const openAnnounced = (content: string | undefined, conversation?: string, item?: string) =>
  content
    ? invoke<PillView>("pill.open", {
        content,
        ...(conversation ? { conversation } : {}),
        ...(item ? { item } : {}),
      })
    : openConversation(conversation);

/** Le texte entier d’une nouvelle, au centre : jamais la grande fenêtre (AP-155). */
export const openNews = (news: string) => invoke<PillView>("pill.open", { news });

/** Ouvre le fil d’un agent dans la fenêtre d’Alfred (AP-50) ; même destination qu’un compte rendu d’agent. */
export const openAgent = (agent: string) => openConversation(`agent:${agent}`);
export interface ShortcutStatus {
  shortcut: string;
  default: string;
  active: boolean;
  error: string | null;
}

/** Raccourcis globaux de la pastille, dans l’ordre des Réglages (`src-tauri/src/pill/shortcut.rs`). */
export const PILL_SHORTCUT_IDS = ["pill", "dictate", "write", "live", "bar", "meeting"] as const;
export type PillShortcutId = (typeof PILL_SHORTCUT_IDS)[number];
export type PillShortcuts = Record<PillShortcutId, ShortcutStatus>;

export const readPillShortcuts = () => invoke<PillShortcuts>("pill.shortcuts.get");
export const savePillShortcut = (id: PillShortcutId, shortcut: string) =>
  invoke<PillShortcuts>("pill.shortcuts.set", { id, shortcut });
/** Rend les raccourcis globaux au système pendant la saisie des touches, puis les reprend. */
export const pausePillShortcuts = (paused: boolean) => invoke<void>("pill.shortcuts.pause", { paused });
/** Ferme le micro et passe à la saisie au clavier (AP-41). */
export const writeInstead = () => invoke<PillView>("pill.talk");
/** Envoie la dictée mains libres (AP-34). */
export const sendDictation = () => invoke<PillView>("pill.send");

/** Répondre en réunion (AP-13, `src-tauri/src/pill/meeting.rs`). */
export const sayMeetingReply = () => invoke<{ active: boolean; sent: boolean }>("pill.meeting.say");
export const cancelMeetingReply = () => invoke<{ active: boolean; stopped: boolean }>("pill.meeting.cancel");

/** Réglages de la conversation vocale continue (AP-12, `src-tauri/src/pill/live.rs`). */
export interface LiveSettings {
  /** Silence qui finit une phrase, en millisecondes. */
  endSilenceMs: number;
  /** Silence qui finit la conversation, en secondes ; 0 : jamais. */
  idleSeconds: number;
  /** Parler pendant qu’Alfred parle coupe sa voix (au casque seulement). */
  bargeIn: boolean;
}

export const readLiveSettings = () => invoke<LiveSettings>("pill.live.settings");
export const saveLiveSettings = (patch: Partial<LiveSettings>) => invoke<LiveSettings>("pill.live.setSettings", patch);

export const core = {
  pillActivitiesOpen: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("pill.activities.open", ...args),
  pillActivitiesState: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("pill.activities.state", ...args),
  pillActivitiesStop: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("pill.activities.stop", ...args),
  pillActivitiesStopTask: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("pill.activities.stopTask", ...args),
  pillActivitiesTurnEnded: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("pill.activities.turnEnded", ...args),
  pillLeft: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.left", ...args),
  pillSeen: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.seen", ...args),
  pillState: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.state", ...args),
  pillWork: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("pill.work", ...args),
  rosterList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("roster.list", ...args),
  uiClaim: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.claim", ...args),
  uiResolve: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.resolve", ...args),
  uiWaiting: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ui.waiting", ...args),
};

export const coreEvents = {
  pillActivities: (handler: (payload: unknown) => void) => onNativeEvent("pill:activities", handler),
  pillAgent: (handler: (payload: unknown) => void) => onNativeEvent("pill:agent", handler),
  pillOpen: (handler: (payload: unknown) => void) => onNativeEvent("pill:open", handler),
  pillStop: (handler: (payload: unknown) => void) => onNativeEvent("pill:stop", handler),
  pillTurnWatch: (handler: (payload: unknown) => void) => onNativeEvent("pill:turnWatch", handler),
};

/** Nom choisi par l’appelant (événement qui dépend d’une donnée). */
export { onNativeEvent as onCoreEvent } from "../../lib/native";

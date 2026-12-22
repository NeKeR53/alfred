/**
 * Pastille d’Alfred (AP-2 à AP-5, `docs/agents-et-pastille.md`) : l’état vit dans le cœur (`src-tauri/src/pill`), les
 * fenêtres de la pastille et du calque l’affichent (`pill.state`, événement `pill:state`) et lui disent ce que fait
 * l’utilisateur. Le raccourci global et le micro sont tenus par le cœur : une fenêtre qui charge encore ne perd rien.
 */
import { invoke, onNativeEvent } from "../../lib/native";

export interface PillStatus {
  label: string;
  tone?: "neutral" | "info" | "success" | "warning" | "danger";
}

export interface PillShow {
  /** Titre de la fenêtre. */
  label: string;
  /** Petite ligne au-dessus du titre : de qui, quand (AP-90). */
  caption?: string;
  fields?: { label: string; value: string }[];
  /** Vide si `image` est donnée. */
  body: string;
  /** Image à juger, par son chemin complet : une maquette, une capture (AP-57). */
  image?: string;
  marks?: { text: string; source?: string }[];
  sources?: string[];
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
  /** Carte d’accord d’Alfred doublée dans la pastille (AP-5). */
  approval?: { id: string; detail: string; options: { id: string; kind: "allow" | "allowAlways" | "deny" }[] };
  askedAt: number;
}

export type PillPhase =
  | { kind: "closed" }
  | { kind: "listening" }
  | { kind: "typing"; change?: [string, string] }
  | { kind: "thinking" }
  | { kind: "reply"; text: string }
  /** Réponse entière d’Alfred (AP-54) : elle se lit et défile dans la carte. */
  | { kind: "longReply"; conversation: string; text: string }
  /** Compte rendu d’un travail fini hors de la pastille : elle paraît seule et reste jusqu’à « Fermer ». */
  | {
      kind: "report";
      conversation: string;
      text: string;
      title?: string;
      agent?: { id: string; name: string };
      /** Le travail n’a pas pu se faire : la carte montre une erreur, `text` en est la cause (AP-63). */
      failed?: boolean;
    }
  | { kind: "failed"; message: string; conversation?: string }
  /** Conversation vocale continue (AP-12) : `text` est l’entendu (réflexion), le dit (voix), le non-dit (écoute, AP-72). */
  | { kind: "live"; stage: LiveStage; text?: string }
  /** Répondre en réunion (AP-13) : recherche, carte question et réponse, voix, fait ou panne. */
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
  | { kind: "confirmed"; message?: string; undo?: { id: string; expiresAt: number } };

export type LiveStage = "listening" | "thinking" | "speaking";

export type MeetingStage = "searching" | "ready" | "speaking" | "done" | "failed";

export interface PillView {
  phase: PillPhase;
  question: PillQuestion | null;
  /** Questions qui attendent derrière celle affichée. */
  pending: number;
  preview: { question: string; item: string } | null;
  /** La demande à laquelle Alfred répond, si elle tient dans une carte. */
  asked?: string;
  /**
   * Les mots de la demande en cours, tant qu’elle attend sa réponse (AP-91). `agent` : l’agent qui l’a reçue, seulement
   * quand l’aiguilleur la confie seul ou après une correction ; absent, Alfred s’en occupe.
   */
  sent?: { text: string; agent?: string };
  /** Étape en cours du plan de l’agent, pendant qu’il réfléchit (« 2/4 · Écrire la page »). */
  plan?: string;
  /** Raccourci qui a ouvert la dictée, forme de socle-ui (« Alt+Space »), vide s’il est coupé. */
  shortcut: string;
  /** La pastille est dans la moitié haute de l’écran : la barre où l’on parle est en haut, le reste dessous (AP-58). */
  below?: boolean;
  /** Largeur d’un texte à lire, plus petite sur un écran étroit. */
  width?: number;
  /** Côté où les surfaces s’alignent : près d’un bord de l’écran, la barre garde sa place (AP-60). */
  align?: "start" | "center" | "end";
  /** Dictée mains libres (AP-34) : le micro reste ouvert sans tenir la touche. */
  handsFree?: boolean;
  /** Masquée par son raccourci (AP-69) ; sinon la barre est toujours là, au repos. */
  hidden?: boolean;
  /** Questions `ask_user` en attente : le menu de gauche les compte par agent, le panneau de l’agent les nomme. */
  waiting?: { id: string; conversation: string; question: string }[];
}

/** Identifiant de l’action « Montre-moi » (`questions.rs`). */
export const SHOW_ACTION = "__show";

export const CLOSED_VIEW: PillView = {
  phase: { kind: "closed" },
  question: null,
  pending: 0,
  preview: null,
  shortcut: "",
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

export const resizePill = (width: number, height: number) => invoke<void>("pill.resize", { width, height });
export const focusPill = () => invoke<void>("pill.focus");
export const dismissPill = () => invoke<PillView>("pill.dismiss");
/** « Fermer » d’un message ou d’une carte : lui seul s’en va, la barre reste (AP-61). `notice` : un avis tenu ici. */
export const closeSurface = (surface: "message" | "question" | "notice") => invoke<PillView>("pill.close", { surface });
export const submitText = (text: string) => invoke<PillView>("pill.submit", { text });
export const answerItem = (question: string, item: string) => invoke<PillView>("pill.answer", { question, item });
export const answerChoice = (question: string, choice: string) => invoke<PillView>("pill.answer", { question, choice });
export const answerAction = (question: string, action: string, item?: string | null) =>
  invoke<PillView>("pill.answer", { question, action, ...(item ? { item } : {}) });
export const showItem = (question: string, item: string) => invoke<PillView>("pill.show", { question, item });
/** Ferme les contenus montrés au centre ; une question qui attend encore garde sa carte. */
export const closePreview = () => invoke<PillView>("pill.preview", { action: "close" });
/** Met un autre contenu devant (AP-90). */
export const showInFront = (item: string) => invoke<PillView>("pill.preview", { action: "front", item });
/** Ramène la carte d’une question en attente, même fermée par Échap. */
export const revealQuestion = (question: string) => invoke<PillView>("pill.reveal", { question });
/** La question n’attend plus ; l’agent n’est pas relancé. */
export const forgetQuestion = (question: string) => invoke<PillView>("pill.forget", { question });
export const undoAction = (id: string) => invoke<PillView>("pill.undo", { id });
export const openConversation = (conversation?: string) =>
  invoke<PillView>("pill.open", conversation ? { conversation } : {});

/** Ouvre le fil d’un agent dans la fenêtre d’Alfred (AP-50) ; même destination qu’un compte rendu d’agent. */
export const openAgent = (agent: string) => openConversation(`agent:${agent}`);
/** L’utilisateur prend la pastille : le cœur déplace sa fenêtre et retient sa place (AP-50). */
export const dragPill = () => invoke<void>("pill.drag");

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
export const startMeetingReply = () => invoke<{ active: boolean }>("pill.meeting.start");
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

export const startLive = () => invoke<{ active: boolean }>("pill.live.start");
export const stopLive = () => invoke<{ active: boolean; stopped: boolean }>("pill.live.stop");
export const silenceLive = () => invoke<void>("pill.live.silence");
export const readLiveSettings = () => invoke<LiveSettings>("pill.live.settings");
export const saveLiveSettings = (patch: Partial<LiveSettings>) => invoke<LiveSettings>("pill.live.setSettings", patch);

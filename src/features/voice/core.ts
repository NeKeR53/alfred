/** Voix d’Alfred : dictée (modèle local) et lecture à voix haute, servies par le backend (`voice.*`). */

import { invoke, notifySystem, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";

/** `qwen` : la voix d’Alfred (Qwen3-TTS en local, voix clonée). */
type TtsBackend = "qwen" | "system" | "kokoro";

export interface VoiceConfig {
  /** Modèle de dictée téléchargé par Alfred ; `null` : le fichier `whisperModel` indiqué à la main. */
  whisperLevel: string | null;
  /** Fichier de modèle indiqué à la main, pour qui l’a déjà. */
  whisperModel: string;
  language: string;
  voice: string;
  /** Débit de la voix du système, en mots par minute (0 : celui de la voix). */
  rate: number;
  ttsBackend: TtsBackend;
  kokoroPython: string | null;
  kokoroModel: string | null;
  kokoroVoices: string | null;
  kokoroVoice: string;
  /** Échantillon de la voix à cloner ; `null` : la voix d’Alfred. */
  qwenReference: string | null;
  /** L’enregistrement de l’utilisateur, gardé quand Alfred reprend sa voix. */
  qwenOwnReference?: string | null;
  qwenReferenceText: string;
  partialIntervalMs: number;
  /** Lire à voix haute la réponse de l’agent à une demande dictée. */
  readReplies: boolean;
  /** Lire aussi la réponse à une demande tapée dans la pastille (AP-11). */
  readPillTyped: boolean;
  /** Voix active : coupée, ni dictée ni lecture, et rien ne reste chargé. */
  enabled: boolean;
  /** Dictée permise ; bloquée, le micro ne s’ouvre pour personne, même si l’on parle. */
  dictation: boolean;
  /** Dictée : un silence de cette durée après avoir parlé envoie le message (0 : jamais). */
  pauseSendMs: number;
}

export interface VoiceStatus {
  /** Un modèle de dictée est indiqué. */
  configured: boolean;
  /** Pourquoi la dictée ne peut pas démarrer ; `null` si elle le peut. */
  listenError: string | null;
  /** Pourquoi la lecture ne peut pas démarrer ; `null` si elle le peut. */
  speakError: string | null;
  listening: boolean;
  readReplies: boolean;
  readPillTyped?: boolean;
  enabled: boolean;
  dictation: boolean;
  /** Dictée : un silence de cette durée après avoir parlé envoie le message (0 : jamais). */
  pauseSendMs: number;
  /** Ce qui passe par un service en ligne. */
  service?: { transcription: boolean; speech: boolean };
  /** Le modèle de la voix d’Alfred est téléchargé. */
  qwenInstalled: boolean;
  /** Son téléchargement en cours, ou le dernier échec. */
  qwenDownload?: { received: number; total: number } | { error: string } | null;
}

export type VoiceEvent =
  | { type: "level"; rms: number }
  | { type: "partial"; text: string }
  | { type: "final"; text: string }
  | { type: "speech_started" }
  | { type: "utterance"; text: string }
  | { type: "speech_finished"; interrupted: boolean }
  /** Un enregistrement pour la bibliothèque de voix ; `done` : arrêté de lui-même. */
  | { type: "recording"; seconds: number; done: boolean }
  | { type: "error"; message: string };

export const getVoiceSettings = () => invoke<VoiceConfig>("voice.settings.get");
export const saveVoiceSettings = (config: VoiceConfig) => invoke<VoiceStatus>("voice.settings.set", { config });
/** Fait parler Alfred avec Kokoro, depuis ces fichiers. */
export async function chooseKokoro(files: { python: string; model: string; voices: string }) {
  const config = await getVoiceSettings();
  return saveVoiceSettings({
    ...config,
    ttsBackend: "kokoro",
    kokoroPython: files.python,
    kokoroModel: files.model,
    kokoroVoices: files.voices,
  });
}
export const getVoiceStatus = () => invoke<VoiceStatus>("voice.status");

export interface SystemVoice {
  id: string;
  label: string;
  /** Code de langue, « fr-FR ». */
  language: string;
}
export const listSystemVoices = () => invoke<SystemVoice[]>("voice.voices");

/** `handler` à chaque annonce du cœur, et quand l’interface en retard se remet à jour. */
function onVoiceNews(event: string, handler: () => void): () => void {
  const stop = onNativeEvent(event, () => handler());
  const stopCatchUp = onCoreCatchUp(handler);
  return () => {
    stop?.();
    stopCatchUp();
  };
}
/** La voix d’Alfred : avancement et fin de son téléchargement. */
export const onAlfredVoice = (handler: () => void) => onVoiceNews("voice:qwen", handler);

/** Active ou coupe la voix ; rend le nouvel état. */
export const setVoiceEnabled = (enabled: boolean) => invoke<VoiceStatus>("voice.enabled.set", { enabled });

export interface VoicePreferences {
  dictation?: boolean;
  pauseSendMs?: number;
  readPillTyped?: boolean;
}

/** Bloque ou permet la dictée et règle ce qui se lit, sans recharger la voix ; rend le nouvel état. */
export const setVoicePreferences = (preferences: VoicePreferences) =>
  invoke<VoiceStatus>("voice.preferences.set", { ...preferences });

export const startListening = () => invoke<void>("voice.listen.start");
export const stopListening = () => invoke<{ text: string }>("voice.listen.stop");
/** Lit `text` (une nouvelle lecture coupe la précédente) ; se résout à la fin de la lecture. */
export const speak = (text: string) => invoke<{ interrupted: boolean }>("voice.speak", { text });
export const stopSpeaking = () => invoke<void>("voice.speak.stop");
/** Alfred est arrêté (AP-80) : la voix se coupe, et ce qu’il allait dire ne se dit plus. */
export const hush = () => invoke<void>("voice.hush");
/** Fin d’un tour, pour la voix. */
export interface EndedTurn {
  conversation: string;
  text: string;
  /** Début du tour. */
  since: number;
  /** Son identifiant : sa réponse ne se dit qu’une fois (AP-161). Absent pour la suite d’une fin déjà reçue. */
  turn?: string;
  /** Qui attend la réponse : l’utilisateur a parlé, il a écrit, ou personne (automatisation, autre agent). */
  origin: "voice" | "typed" | "background";
  /** Question qui finit la réponse écrite. */
  question?: string;
  /** Un sous-agent du harnais travaille encore : la suite viendra. */
  working?: boolean;
}
/**
 * Le cœur dit la fin du tour seulement si c’est nécessaire (AP-134) : le résultat d’une demande faite à la voix, une
 * question qui bloque, ce que l’utilisateur a demandé à entendre. Se résout à la fin de la lecture.
 */
export const speakReply = (turn: EndedTurn) =>
  invoke<{ phrase: string | null; spoken: boolean }>("voice.reply.speak", { ...turn });

/** Réécoute la phrase dite d’une réponse ; rien pendant une dictée ou un appel (AP-145). */
export const replaySaid = (conversation: string, phrase: string) =>
  invoke<{ spoken: boolean }>("voice.reply.replay", { conversation, phrase });

/** Une phrase qu’Alfred a fait entendre, telle que le journal du cœur la garde (AP-153). */
export interface HeardPhrase {
  /** Heure, en millisecondes. */
  at: number;
  conversation: string;
  agent: string;
  phrase: string;
}

/** Les dernières phrases dites d’une conversation, de la plus ancienne à la plus récente. */
export const saidPhrases = (conversation: string) => invoke<HeardPhrase[] | null>("voice.reply.said", { conversation });

/** La phrase d’une réponse se fait entendre. */
export function onSaid(
  handler: (said: { conversation: string; phrase: string; speaking: boolean }) => void,
): () => void {
  return onNativeEvent("voice:said", (payload) => handler(payload as Parameters<typeof handler>[0]));
}

export function onVoiceEvent(handler: (event: VoiceEvent) => void): () => void {
  return onNativeEvent("voice:event", (payload) => handler(payload as VoiceEvent));
}

export const core = {
  voiceLibraryAdd: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.add", ...args),
  voiceLibraryDraftDiscard: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.draft.discard", ...args),
  voiceLibraryDraftPlay: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.draft.play", ...args),
  voiceLibraryDraftText: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.draft.text", ...args),
  voiceLibraryImport: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.import", ...args),
  voiceLibraryList: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.list", ...args),
  voiceLibraryMain: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.main", ...args),
  voiceLibraryPreview: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.preview", ...args),
  voiceLibraryRecordCancel: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.record.cancel", ...args),
  voiceLibraryRecordStart: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.record.start", ...args),
  voiceLibraryRecordStop: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.record.stop", ...args),
  voiceLibraryRemove: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.remove", ...args),
  voiceLibraryRename: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.library.rename", ...args),
  voiceMeetingMicSet: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.meetingMic.set", ...args),
  voiceMeetingMicState: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("voice.meetingMic.state", ...args),
  notifySystem: (...args: Parameters<typeof notifySystem>) => notifySystem(...args),
};

/** Nom choisi par l’appelant (événement qui dépend d’une donnée). */
export { onNativeEvent as onCoreEvent } from "../../lib/native";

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

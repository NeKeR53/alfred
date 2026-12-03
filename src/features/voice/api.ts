/** Voix d’Alfred : dictée (modèle local) et lecture à voix haute, servies par le backend (`voice.*`). */

import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";

/** `qwen` : la voix d’Alfred (Qwen3-TTS en local, voix clonée). */
export type TtsBackend = "qwen" | "system" | "kokoro";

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
  qwenReferenceText: string;
  partialIntervalMs: number;
  /** Lire à voix haute la réponse de l’agent à une demande dictée. */
  readReplies: boolean;
  /** Voix active : coupée, ni dictée ni lecture, et rien ne reste chargé. */
  enabled: boolean;
  /** Dictée permise ; bloquée, le micro ne s’ouvre pour personne, même si l’on parle. */
  dictation: boolean;
  /** Lire à voix haute les notifications des pages et des fonctions de l’espace. */
  readNotifications: boolean;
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
  enabled: boolean;
  dictation: boolean;
  readNotifications: boolean;
  /** Dictée : un silence de cette durée après avoir parlé envoie le message (0 : jamais). */
  pauseSendMs: number;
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
  | { type: "error"; message: string };

export const getVoiceSettings = () => invoke<VoiceConfig>("voice.settings.get");
export const saveVoiceSettings = (config: VoiceConfig) => invoke<VoiceStatus>("voice.settings.set", { config });
export const getVoiceStatus = () => invoke<VoiceStatus>("voice.status");
/** Réglages vocaux d’Argos, s’il est installé ; rien n’est enregistré. */
export const importArgosVoice = () => invoke<VoiceConfig>("voice.importArgos");

export interface SystemVoice {
  id: string;
  label: string;
  /** Code de langue, « fr-FR ». */
  language: string;
}
export const listSystemVoices = () => invoke<SystemVoice[]>("voice.voices");

/** Télécharge la voix d’Alfred en arrière-plan ; rend l’état, avec l’avancement. */
export const installAlfredVoice = () => invoke<VoiceStatus>("voice.qwen.install");

export interface WhisperLevel {
  id: string;
  /** Nom affiché, « Parakeet Ultra ». */
  label: string;
  /** Dépôt Hugging Face. */
  repo: string;
  file: string;
  bytes: number;
  /** Ce qu’il apporte, en une ligne. */
  summary: string;
  installed: boolean;
  /** Révision téléchargée, en court. */
  revision: string | null;
}

export interface WhisperLevels {
  levels: WhisperLevel[];
  /** Niveau choisi ; `null` : un fichier indiqué à la main (`custom`), ou rien. */
  current: string | null;
  custom: string | null;
  recommended: string;
  recommendedReason: string;
  downloading: { level: string; received: number; total: number } | null;
  error: { level: string; message: string } | null;
}

export const getWhisperLevels = () => invoke<WhisperLevels>("voice.whisper.levels");
/** Télécharge un niveau par la source des modèles ; une fois là, la dictée s’en sert. */
export const downloadWhisperLevel = (level: string) => invoke<WhisperLevels>("voice.whisper.download", { level });
/** Choisit un niveau déjà téléchargé. */
export const chooseWhisperLevel = (level: string) => invoke<WhisperLevels>("voice.whisper.use", { level });
/** Supprime un niveau téléchargé pour libérer la place. */
export const removeWhisperLevel = (level: string) => invoke<WhisperLevels>("voice.whisper.remove", { level });
/** `handler` à chaque annonce du cœur, et quand l’interface en retard se remet à jour. */
function onVoiceNews(event: string, handler: () => void): () => void {
  const stop = onNativeEvent(event, () => handler());
  const stopCatchUp = onCoreCatchUp(handler);
  return () => {
    stop?.();
    stopCatchUp();
  };
}
export const onWhisperLevels = (handler: () => void) => onVoiceNews("voice:whisper", handler);
/** La voix d’Alfred : avancement et fin de son téléchargement. */
export const onAlfredVoice = (handler: () => void) => onVoiceNews("voice:qwen", handler);

/** Active ou coupe la voix ; rend le nouvel état. */
export const setVoiceEnabled = (enabled: boolean) => invoke<VoiceStatus>("voice.enabled.set", { enabled });

export interface VoicePreferences {
  dictation?: boolean;
  readNotifications?: boolean;
  pauseSendMs?: number;
}

/** Bloque ou permet la dictée, lit ou non les notifications, sans recharger la voix ; rend le nouvel état. */
export const setVoicePreferences = (preferences: VoicePreferences) =>
  invoke<VoiceStatus>("voice.preferences.set", { ...preferences });

export const startListening = () => invoke<void>("voice.listen.start");
export const stopListening = () => invoke<{ text: string }>("voice.listen.stop");
export const cancelListening = () => invoke<void>("voice.listen.cancel");
/** Lit `text` (une nouvelle lecture coupe la précédente) ; se résout à la fin de la lecture. */
export const speak = (text: string) => invoke<{ interrupted: boolean }>("voice.speak", { text });
export const stopSpeaking = () => invoke<void>("voice.speak.stop");
/** Lecture au fil de l’eau : commence (coupe ce qui se dit), ajoute du texte (chaque phrase complète est dite), finit. */
export const beginStreamedSpeech = () => invoke<void>("voice.stream.begin");
export const addStreamedSpeech = (text: string) => invoke<void>("voice.stream.delta", { text });
export const endStreamedSpeech = () => invoke<void>("voice.stream.end");

export function onVoiceEvent(handler: (event: VoiceEvent) => void): () => void {
  return onNativeEvent("voice:event", (payload) => handler(payload as VoiceEvent));
}

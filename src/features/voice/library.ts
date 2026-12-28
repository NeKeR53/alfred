/** La bibliothèque de voix (AP-169) : les commandes `voice.library.*` du cœur. */
import { invoke } from "../../lib/native";

export interface LibraryVoice {
  id: string;
  name: string;
  seconds: number;
  createdAt: number;
}

export interface VoiceList {
  voices: LibraryVoice[];
  /** `alfred`, `computer`, `kokoro`, ou l’identifiant d’une voix de la bibliothèque. */
  main: string;
  /** Kokoro est installé. */
  kokoro: boolean;
}

/** Un enregistrement ou un import, pas encore gardé. */
export interface VoiceDraft {
  draft: string;
  seconds: number;
  quality: "good" | "short" | "tooShort";
  warnings: ("low" | "clipped" | "noisy")[];
}

export const listVoices = () => invoke<VoiceList>("voice.library.list");
export const renameVoice = (id: string, name: string) => invoke<VoiceList>("voice.library.rename", { id, name });
export const removeVoice = (id: string) => invoke<VoiceList>("voice.library.remove", { id });
export const chooseMainVoice = (id: string) => invoke<VoiceList>("voice.library.main", { id });
/** Dit `text` avec cette voix ; se résout à la fin. */
export const previewVoice = (id: string, text: string) => invoke<unknown>("voice.library.preview", { id, text });
export const startRecording = () => invoke<void>("voice.library.record.start");
export const stopRecording = () => invoke<VoiceDraft>("voice.library.record.stop");
export const cancelRecording = () => invoke<void>("voice.library.record.cancel");
export const importVoice = (path: string) => invoke<VoiceDraft>("voice.library.import", { path });
/** Ce que dit le brouillon, transcrit sur cet ordinateur. `expected` : le texte à lire. */
export const draftText = (draft: string, expected?: string) =>
  invoke<{ text: string; missing: boolean }>("voice.library.draft.text", { draft, expected });
export const playDraft = (draft: string) => invoke<void>("voice.library.draft.play", { draft });
export const discardDraft = () => invoke<void>("voice.library.draft.discard");
/** Garde le brouillon : une voix de plus, ou `id` refaite. */
export const addVoice = (voice: { draft: string; name: string; text: string; id?: string }) =>
  invoke<VoiceList>("voice.library.add", voice);

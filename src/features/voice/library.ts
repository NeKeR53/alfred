/** La bibliothèque de voix (AP-169) : les commandes `voice.library.*` du cœur. */
import { core } from "./core";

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

export const listVoices = () => core.voiceLibraryList<VoiceList>();
export const renameVoice = (id: string, name: string) => core.voiceLibraryRename<VoiceList>({ id, name });
export const removeVoice = (id: string) => core.voiceLibraryRemove<VoiceList>({ id });
export const chooseMainVoice = (id: string) => core.voiceLibraryMain<VoiceList>({ id });
/** Dit `text` avec cette voix ; se résout à la fin. */
export const previewVoice = (id: string, text: string) => core.voiceLibraryPreview<unknown>({ id, text });
export const startRecording = () => core.voiceLibraryRecordStart<void>();
export const stopRecording = () => core.voiceLibraryRecordStop<VoiceDraft>();
export const cancelRecording = () => core.voiceLibraryRecordCancel<void>();
export const importVoice = (path: string) => core.voiceLibraryImport<VoiceDraft>({ path });
/** Ce que dit le brouillon, transcrit sur cet ordinateur. `expected` : le texte à lire. */
export const draftText = (draft: string, expected?: string) =>
  core.voiceLibraryDraftText<{ text: string; missing: boolean }>({ draft, expected });
export const playDraft = (draft: string) => core.voiceLibraryDraftPlay<void>({ draft });
export const discardDraft = () => core.voiceLibraryDraftDiscard<void>();
/** Garde le brouillon : une voix de plus, ou `id` refaite. */
export const addVoice = (voice: { draft: string; name: string; text: string; id?: string }) =>
  core.voiceLibraryAdd<VoiceList>(voice);

/** SDK : voix. */

import { request } from "./bridge";

// --- Voix ------------------------------------------------------------------------------------------------------

export const voice = {
  /**
   * Lit `text` à voix haute avec la voix d’Alfred (Réglages › Voix) et se résout à la fin de la lecture.
   * Une nouvelle lecture coupe la précédente ; `interrupted` dit si celle-ci a été coupée avant la fin.
   */
  speak(text: string): Promise<{ interrupted: boolean }> {
    return request("voice.speak", { text });
  },
  /** Coupe la lecture en cours, quelle qu’en soit l’origine. */
  stopSpeaking(): Promise<void> {
    return request<void>("voice.stopSpeaking", {});
  },
  /**
   * Ouvre le micro (page ou panneau seulement). La première fois, l’utilisateur l’accorde à la page. La promesse se
   * résout quand l’écoute a commencé, après le chargement du modèle de transcription au premier usage.
   */
  startListening(): Promise<void> {
    return request<void>("voice.startListening", {});
  },
  /** Ferme le micro et rend la transcription (vide si rien de net n’a été entendu). */
  stopListening(): Promise<{ text: string }> {
    return request("voice.stopListening", {});
  },
  /** Ferme le micro sans rien transcrire. */
  cancelListening(): Promise<void> {
    return request<void>("voice.cancelListening", {});
  },
  /**
   * Transcrit un fichier audio du module (`FileInfo.id` : ogg/opus, mp3, m4a, wav, flac, mp4) sur cet ordinateur, avec
   * le modèle de transcription choisi par l’utilisateur. `text` est vide si le son ne dit rien. Un fichier à la fois :
   * les autres attendent. Rejet si aucun modèle n’est téléchargé, avec où le télécharger.
   */
  transcribe(id: string): Promise<{ text: string; durationMs: number }> {
    return request("voice.transcribe", { id });
  },
  /** Arrête la transcription de ce fichier (`transcribe` est alors rejeté) ; sans `id`, toutes celles de l’appelant. */
  cancelTranscription(id?: string): Promise<{ cancelled: number }> {
    return request("voice.cancelTranscription", { ...(id ? { id } : {}) });
  },
};

/** SDK : mémoire. */

import { request } from "./bridge";

// --- Mémoire --------------------------------------------------------------------------------------------------

/** Ce que le module demande de garder en mémoire. */
export interface MemoryNote {
  /** Titre court : « Point budget avec Marie ». */
  title?: string;
  /** Contenu en Markdown : résumé, puis `- [decision] …`, `- [action] …`, `- [fait] …`. */
  text?: string;
  /** Type d’événement (`reunion`, `facture`…) ; `note` par défaut. */
  kind?: string;
  people?: string[];
  project?: string;
  /** Texte brut (transcription, texte lu), effacé après la durée de conservation ; le résumé reste. */
  raw?: string;
}

/** Un fichier texte que le module envoie dans la mémoire : `text`, ou `file` (l’`id` d’un fichier de `files`). */
export interface MemoryFile {
  /** Nom du fichier : « reunion-12.txt ». Le même nom remplace le fichier précédent. Par défaut, celui de `file`. */
  name?: string;
  /** Contenu en texte ou en Markdown, 2 Mo au plus. */
  text?: string;
  file?: string;
  /** Titre montré dans la mémoire ; le nom par défaut. */
  title?: string;
  people?: string[];
  project?: string;
}

/** Ce qu’est devenu l’envoi. Seuls `saved` et `unchanged` disent que le fichier est dans la mémoire. */
export interface MemoryFileResult {
  saved: boolean;
  status: "saved" | "unchanged" | "module-off" | "memory-off" | "paused" | "secret" | "examples";
  /** Chemin dans la mémoire, si le fichier y est. */
  path?: string;
  /** Pourquoi rien n’est parti, en une phrase à montrer telle quelle. */
  reason?: string;
}

/**
 * Mémoire de l’utilisateur : le module y note ce qui s’est passé (une réunion et son compte rendu, un document lu).
 * Rien n’est gardé si l’utilisateur n’a pas activé la mémoire pour ce module : `saved` le dit, sans erreur. Les
 * événements publiés (`events.publish`) y entrent aussi d’eux-mêmes.
 */
export const memory = {
  note(note: MemoryNote): Promise<{ saved: boolean; path?: string; reason?: string }> {
    return request("memory.note", { ...note });
  },
  /**
   * Garde un fichier texte (une transcription, un rapport). Le module déclare `memory` dans `module.json` ; rien ne part
   * tant que l’utilisateur n’a pas activé « Envoyer dans la mémoire » dans ses réglages : `status` le dit, sans erreur.
   */
  addFile(file: MemoryFile): Promise<MemoryFileResult> {
    return request("memory.addFile", { ...file });
  },
};

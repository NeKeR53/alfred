/** SDK : recherche, par les mots et par le sens. */

import { request } from "./bridge";

// --- Recherche plein texte ------------------------------------------------------------------------------------

export interface SearchResult<Key = string | number> {
  /** Valeur de la colonne `key` de l’index : l’identifiant de la ligne trouvée. */
  key: Key;
  /** Pertinence : plus grand = meilleur. */
  score: number;
  /** Extrait du texte autour des mots trouvés. */
  snippet: string;
  /** Le même extrait en morceaux, `match` pour les mots trouvés (à mettre en gras). */
  parts: { text: string; match: boolean }[];
}

export interface SearchOptions {
  /** 20 par défaut, 200 au plus. */
  limit?: number;
  offset?: number;
  /** Chaque mot peut n’être qu’un début de mot (vrai par défaut : recherche pendant la frappe). */
  prefix?: boolean;
  /** Le texte est une requête FTS5 (`"mot exact"`, `OR`, `NOT`, `NEAR`, `colonne:mot`) au lieu de mots libres. */
  raw?: boolean;
}

/** Recherche plein texte dans un index déclaré par le module (`search` de `module.json`). */
export const search = {
  query<Key = string | number>(
    index: string,
    text: string,
    options: SearchOptions = {},
  ): Promise<{ total: number; results: SearchResult<Key>[] }> {
    return request("search.query", { index, text, ...options });
  },
};

// --- Recherche par le sens ------------------------------------------------------------------------------------

/**
 * Recherche sémantique dans un index déclaré par le module (`semantic` de `module.json`) : les lignes dont le sens
 * est le plus proche de la question, même sans mot en commun. Le modèle tourne sur l’ordinateur.
 */
export const semantic = {
  /** `score` : similarité de -1 à 1, plus grand = plus proche. `pending` : lignes pas encore calculées. */
  search<Key = string | number>(
    index: string,
    text: string,
    options: { limit?: number } = {},
  ): Promise<{ pending: number; results: { key: Key; score: number }[] }> {
    return request("semantic.search", { index, text, ...options });
  },
  /**
   * Lignes calculées et en attente ; `model` : « ready », « missing » (pas téléchargé) ou « downloading ». `files`,
   * pour un index qui cite des fichiers : ceux du module dont le texte reste à lire, ceux qui attendent le modèle
   * d’OCR, et ceux qui ne se lisent pas.
   */
  status(index: string): Promise<{
    indexed: number;
    pending: number;
    model: "ready" | "missing" | "downloading";
    files?: { pending: number; waitingOcr: number; failed: number };
  }> {
    return request("semantic.status", { index });
  },
};

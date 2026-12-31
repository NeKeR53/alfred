/** SDK : secrets. */

import { request } from "./bridge";

// --- Secrets scellés -------------------------------------------------------------------------------------------

/** Préfixe des références de secret (`alfred-secret-ref:v1:<nonce>`). */
export const SECRET_REF_PREFIX = "alfred-secret-ref:v1:";

/** Ligne d’un fichier `.env` : une référence de secret (`ref`) ou une valeur ordinaire (`value`). */
export type EnvEntry = { name: string; ref: string } | { name: string; value: string | number | boolean | null };

/**
 * Valeurs scellées : un champ qu’un client déclare secret (`sealed`) arrive à la fonction, puis à la page, sous
 * forme de référence opaque, valable cinq minutes pour ce module. **Aucune page ne reçoit jamais la valeur** : elle
 * ne s’affiche que dans une boîte de la coquille, après un clic de l’utilisateur, et ne s’écrit que dans un `.env`
 * dont l’utilisateur choisit l’emplacement. Une fonction ne peut ni l’afficher ni l’écrire.
 */
export const secrets = {
  /** Le texte est-il une référence de secret ? */
  isRef(value: unknown): value is string {
    return typeof value === "string" && value.startsWith(SECRET_REF_PREFIX);
  },
  /**
   * Ouvre la boîte de la coquille qui affiche la valeur (« Afficher », « Copier ») : `label` dit ce que c’est
   * (« DB_PASSWORD »). Rend `{ shown }` (vrai si l’utilisateur l’a affichée ou copiée), jamais la valeur.
   */
  reveal(ref: string, options: { label?: string } = {}): Promise<{ shown: boolean }> {
    return request("secrets.reveal", { ref, ...options });
  },
  /**
   * Fait choisir à l’utilisateur où enregistrer un `.env`, puis l’écrit en natif (valeurs entre guillemets,
   * échappées). `name` : nom proposé (`.env`). Rend `{ saved: false }` si l’utilisateur annule.
   */
  writeEnvFile(options: { name?: string; entries: EnvEntry[] }): Promise<{ saved: boolean; written?: number }> {
    return request("secrets.writeEnvFile", options);
  },
};

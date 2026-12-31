/** SDK : fonctions des modules et leur ligne de commande. */

import { request } from "./bridge";

export const functions = {
  /** Appelle une fonction de l’espace : « fonction » pour le module courant, « module/fonction » sinon. */
  call<Output = unknown>(reference: string, input: unknown = {}): Promise<Output> {
    return request<Output>("functions.call", { function: reference, input });
  },
};

// --- Outils en ligne de commande du module ---------------------------------------------------------------------

/** Options d’un appel à un outil en ligne de commande (`cli`). */
export interface CliOptions {
  /** Texte envoyé sur l’entrée standard. */
  stdin?: string;
  /** Rend la sortie standard lue comme du JSON ; un code de sortie non nul rejette la promesse. */
  json?: boolean;
  /** Délai en secondes (60 par défaut, 600 au plus). Dépassé, le programme est arrêté et la promesse rejetée. */
  timeout?: number;
  /**
   * Arrêt voulu, en secondes (600 au plus), pour un programme qui ne finit pas seul (une écoute) : ce qu’il a écrit
   * jusque-là est rendu, avec `stopped: true`. Ne va pas avec `json`.
   */
  stopAfter?: number;
  /**
   * Nom d’un canal du module (`"ecoute"` → `"<module>:ecoute"`) qui reçoit la sortie standard et stderr au fil de
   * l’eau, par lignes entières, masquées : la page les lit par `useChannel("<module>:ecoute")` pendant que l’outil
   * tourne, et `stream` (`stdout` ou `stderr`) dit d’où vient chaque événement.
   * Fermer le canal (`channels.close`, ou quitter la page) arrête l’outil, comme `stopAfter`. Ne va pas avec `json`.
   */
  channel?: string;
  /**
   * Compte confié à l’outil : l’identifiant d’un compte du besoin nommé par `cli.<outil>.account.client`
   * (`client(besoin).instances()`). Ses secrets vont à l’outil seul ; ils sont masqués dans ce qu’il écrit.
   */
  account?: string;
  /** Variables de `cli.<outil>.account.env` à ne pas poser pour cet appel. */
  skipEnv?: string[];
  /** Dossier accordé au module (`folders`) où lancer l’outil, et son sous-dossier ; sinon, celui du module. */
  cwd?: { folder: string; path?: string };
}

/** Résultat brut d’un outil en ligne de commande. `code` est `null` si le programme a été arrêté. */
export interface CliResult {
  code: number | null;
  stdout: string;
  stderr: string;
  /** L’outil a été arrêté par `stopAfter`, ou parce que son canal a été fermé. */
  stopped?: boolean;
  /** Avec `stopAfter` : la sortie dépassait 1 Mo, elle est coupée après une ligne entière. */
  truncated?: boolean;
}

/**
 * Lance un outil en ligne de commande déclaré par le module (`"cli"` de `module.json` ou du skill), sans shell :
 * `cli("gws", ["gmail", "list", "--max", "10"])`. Seuls les outils du module ; `allow` borne le premier argument.
 */
export function cli<Output = unknown>(
  name: string,
  args: string[],
  options: CliOptions & { json: true },
): Promise<Output>;
export function cli(name: string, args?: string[], options?: CliOptions): Promise<CliResult>;
export function cli(name: string, args: string[] = [], options: CliOptions = {}): Promise<unknown> {
  return request("cli.run", { name, args, ...options });
}

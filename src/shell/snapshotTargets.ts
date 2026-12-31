/** Cadres de page inscrits pour une capture : `PageFrame` les inscrit, `pageSnapshot.tsx` les interroge. */

import type { FrameMessage } from "../sdk/protocol";

export interface Target {
  reference: string;
  /** Élément `<iframe>` du cadre, pour retrouver un cadre affiché à sa place dans la fenêtre. */
  frame: () => HTMLIFrameElement | null;
  post: (message: FrameMessage) => void;
  ready: boolean;
  readyAt: number;
  hidden: boolean;
  parked: () => boolean;
  /** Le cadre montre des données d’exemple. */
  examples: boolean;
  /** Jeton du cadre invisible chargé pour une capture : deux captures de la même page ne se confondent pas. */
  token?: string;
  /** Requêtes de la page en cours (fonctions, base, services) et heure de la dernière. */
  inflight: number;
  lastActivity: number;
  waiting: Map<string, (payload: unknown) => void>;
  onReady: Set<() => void>;
}

export const targets = new Set<Target>();

/**
 * Inscrit le cadre d’une page affichée. PageFrame transmet `ready`, `error` (une page en échec se décrit aussi) et
 * `description` ; renvoie la fonction qui désinscrit le cadre.
 */
export function registerSnapshotTarget(
  reference: string,
  post: (message: FrameMessage) => void,
  hidden = false,
  frame: () => HTMLIFrameElement | null = () => null,
  examples = false,
  token?: string,
  /** Cadre gardé monté mais masqué : il n’est pas à l’écran, une capture en charge un autre. */
  parked: () => boolean = () => false,
) {
  const target: Target = {
    reference,
    frame,
    post,
    ready: false,
    readyAt: 0,
    hidden,
    parked,
    examples,
    ...(token ? { token } : {}),
    inflight: 0,
    lastActivity: 0,
    waiting: new Map(),
    onReady: new Set(),
  };
  targets.add(target);
  return {
    ready() {
      if (target.ready) return;
      target.ready = true;
      target.readyAt = Date.now();
      for (const listener of [...target.onReady]) listener();
    },
    receive(payload: unknown) {
      const id = (payload as { id?: unknown } | null)?.id;
      if (typeof id !== "string") return;
      target.waiting.get(id)?.(payload);
    },
    /** Une requête de la page commence (`1`) ou se termine (`-1`). */
    busy(delta: 1 | -1) {
      target.inflight = Math.max(0, target.inflight + delta);
      target.lastActivity = Date.now();
    },
    dispose() {
      targets.delete(target);
    },
  };
}

/**
 * Surveillance du silence, reprise de OneApp : un CLI muet en pleine réponse (texte coupé) ou en réflexion sans outil
 * voit son tour arrêté, au lieu de rester « en cours » sans fin. Aucune limite tant qu’un outil ou une commande
 * s’exécute, ni pendant qu’une demande d’accord ou une question attend l’utilisateur.
 */
import { messages } from "../../i18n";
import type { Turn } from "./model";

/** Durées de silence du CLI au-delà desquelles un tour est considéré comme interrompu. */
export interface SilenceWatch {
  checkMs: number;
  streamMs: number;
  thinkingMs: number;
}

const SETTLED = new Set<string>(["completed", "failed", "cancelled", "stopped"]);

/** AP-185 : temps d’éveil laissé au lancement d’un tour avant de le dire non démarré. */
export const LAUNCH_WAIT_MS = 60_000;

/** Après une fin retenue, le silence qui dit que le harnais n’ouvrira pas de suite (AP-137). */
export const HELD_END_MS = 20_000;

export const DEFAULT_SILENCE_WATCH: SilenceWatch = { checkMs: 10_000, streamMs: 3 * 60_000, thinkingMs: 15 * 60_000 };

/**
 * Silence permis pour ce tour, comme `silenceLimit` de OneApp ; `undefined` quand un outil travaille encore après
 * la dernière réponse : placé après elle, ou mis à jour depuis.
 */
export function silenceLimit(turn: Turn, watch: SilenceWatch = DEFAULT_SILENCE_WATCH): number | undefined {
  const { items } = turn;
  let lastMessage = items.length - 1;
  while (lastMessage >= 0 && items[lastMessage]?.kind !== "message") lastMessage -= 1;
  const lastMessageAt = items[lastMessage]?.occurredAt ?? 0;
  const toolRunning = items.some(
    (item, index) =>
      item.kind === "activity" &&
      item.activityKind !== "analysis" &&
      !SETTLED.has(item.status) &&
      (lastMessage < 0 || index > lastMessage || (item.occurredAt ?? 0) > lastMessageAt),
  );
  if (toolRunning) return undefined;
  return items.at(-1)?.kind === "message" ? watch.streamMs : watch.thinkingMs;
}

/** Message du tour arrêté par la surveillance. */
export function silenceMessage(silenceMs: number, writing: boolean): string {
  const minutes = Math.max(1, Math.round(silenceMs / 60_000));
  return messages().agent.silence(minutes, writing);
}

/** Tour suivi par la surveillance. */
export interface WatchedTurn {
  id: string;
  turn: Turn;
  /** Dernier signe du CLI pour ce tour. */
  lastEventAt: number;
  /**
   * Le silence est normal : une demande d’accord ou une question attend l’utilisateur, le CLI se lance, ou un message
   * est en train d’être glissé dans la réponse.
   */
  waitingForUser: boolean;
  /** Le harnais a annoncé une fin, retenue au cas où il ouvrirait lui-même la suite. */
  endHeld?: boolean;
  /** Le lancement (session, envoi) n’a encore rien répondu (AP-185). */
  launching?: boolean;
}

/**
 * Une seule surveillance pour tous les tours en cours ; elle s’arrête d’elle-même quand plus aucun tour ne travaille
 * et repart au tour suivant (`start`).
 */
export function createSilenceWatch(options: {
  running: () => WatchedTurn[];
  fail: (id: string, message: string) => void;
  /** Rien n’a suivi la fin retenue : elle vaut. */
  end: (id: string) => void;
  /** Le lancement n’a pas répondu en `LAUNCH_WAIT_MS` d’éveil (AP-185). */
  unstarted?: (id: string) => void;
  watch?: () => SilenceWatch;
  now?: () => number;
}) {
  let timer: ReturnType<typeof setInterval> | undefined;
  const settings = () => options.watch?.() ?? DEFAULT_SILENCE_WATCH;
  const now = options.now ?? (() => Date.now());
  /**
   * Attente de chaque lancement, par tour. Un passage ne compte pas plus que son pas : la veille du poste, que
   * l’horloge compte d’un coup, ne fait rien échoir.
   */
  const launches = new Map<string, { seenAt: number; waited: number }>();
  const check = () => {
    const running = options.running();
    if (!running.length) {
      stop();
      return;
    }
    for (const { id, turn, lastEventAt, waitingForUser, endHeld, launching } of running) {
      if (launching) {
        const seen = launches.get(turn.id);
        const waited = seen ? seen.waited + Math.min(now() - seen.seenAt, settings().checkMs) : 0;
        launches.set(turn.id, { seenAt: now(), waited });
        if (waited >= LAUNCH_WAIT_MS) options.unstarted?.(id);
        continue;
      }
      launches.delete(turn.id);
      if (waitingForUser) continue;
      if (endHeld) {
        if (now() - lastEventAt > HELD_END_MS) options.end(id);
        continue;
      }
      const limit = silenceLimit(turn, settings());
      const silence = now() - lastEventAt;
      if (limit === undefined || silence <= limit) continue;
      options.fail(id, silenceMessage(silence, turn.items.at(-1)?.kind === "message"));
    }
  };
  const stop = () => {
    clearInterval(timer);
    timer = undefined;
  };
  return {
    start() {
      if (!timer) timer = setInterval(check, settings().checkMs);
    },
    stop,
    check,
  };
}

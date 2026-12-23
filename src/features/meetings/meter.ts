/**
 * Le son d’une réunion et sa durée, dix fois par seconde (`meetings:level`). Rien ne passe par l’état de React : l’onde
 * lit la mesure elle-même, et le reste de l’écran ne se redessine pas.
 */
import { onNativeEvent } from "../../lib/native";
import { levelOf } from "../pill/store";

export interface MeterReading {
  /** De 0 à 1, le plus récent en dernier. */
  levels: readonly number[];
  elapsedMs: number;
  isMuted?: boolean;
}
export interface Meter {
  subscribe: (listener: () => void) => () => void;
  read: () => MeterReading;
}

/** Ce que l’onde montre au plus. */
const KEPT = 64;

const meters = new Map<string, Meter>();
/** Sans lecteur en ce moment : une vue qui revient retrouve le même objet et la même durée. */
const idle = new Set<string>();

/** Le même objet pour toute la réunion ; l’écoute des niveaux s’arrête avec le dernier lecteur. */
export function meterOf(meeting: string): Meter {
  const known = meters.get(meeting);
  if (known) return known;
  // Les réunions d’avant, que plus personne ne regarde.
  for (const old of idle) meters.delete(old);
  idle.clear();
  let reading: MeterReading = { levels: [], elapsedMs: 0 };
  const listeners = new Set<() => void>();
  let stop: (() => void) | undefined;
  const meter: Meter = {
    read: () => reading,
    subscribe: (listener) => {
      listeners.add(listener);
      idle.delete(meeting);
      stop ??= onNativeEvent("meetings:level", (payload) => {
        const event = payload as { id: string; mic?: number; system?: number; elapsedMs: number };
        if (event.id !== meeting) return;
        const level = levelOf(Math.max(event.mic ?? 0, event.system ?? 0));
        reading = { levels: [...reading.levels.slice(1 - KEPT), level], elapsedMs: event.elapsedMs };
        for (const notify of listeners) notify();
      });
      return () => {
        listeners.delete(listener);
        if (listeners.size > 0) return;
        stop?.();
        stop = undefined;
        idle.add(meeting);
      };
    },
  };
  meters.set(meeting, meter);
  return meter;
}

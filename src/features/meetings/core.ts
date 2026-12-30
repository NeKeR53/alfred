/** Les appels de `meetings` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke, onNativeEvent } from "../../lib/native";

export const core = {
  meetingsGet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("meetings.get", ...args),
  meetingsSpeakers: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("meetings.speakers", ...args),
  meetingsVoicesList: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("meetings.voices.list", ...args),
};

export const coreEvents = {
  eventsLagged: (handler: (payload: unknown) => void) => onNativeEvent("events:lagged", handler),
  meetingsChanged: (handler: (payload: unknown) => void) => onNativeEvent("meetings:changed", handler),
  meetingsLevel: (handler: (payload: unknown) => void) => onNativeEvent("meetings:level", handler),
  meetingsSample: (handler: (payload: unknown) => void) => onNativeEvent("meetings:sample", handler),
  meetingsSegment: (handler: (payload: unknown) => void) => onNativeEvent("meetings:segment", handler),
};

/** Nom choisi par l’appelant (commande qui dépend d’une donnée). */
export { invoke as callCore } from "../../lib/native";

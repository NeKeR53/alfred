/**
 * Une réunion suivie en direct : la carte de la conversation, l’affichage en grand et le signe près de l’heure lisent
 * tous ici. Le cœur est la source (`src-tauri/src/meetings`).
 *
 * Chemin de chargement : le cadre et la durée s’affichent tout de suite ; `meetings.get` lit une fois la base locale.
 * Ensuite rien ne se relit pour une phrase : elle arrive par `meetings:segment` et s’ajoute. Une passe de la séparation
 * des voix (toutes les 15 s) ne relit que les noms (`meetings.speakers`). Un passage qui n’a pas changé garde le même
 * objet : la liste ne le redessine pas. Une relecture en échec laisse le texte affiché et se dit (`error`).
 */
import { create, type StoreApi, type UseBoundStore } from "zustand";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";

export type MeetingStatus = "recording" | "transcribing" | "diarizing" | "ready" | "failed" | (string & {});

export interface Passage {
  id: string;
  startMs: number;
  endMs: number;
  text: string;
  speaker: string | null;
}
export interface Speaker {
  id: string;
  name: string;
  isNamed: boolean;
}
export interface Summary {
  text: string;
  decisions: string[];
  actions: { task: string; owner?: string; due?: string }[];
}
export interface Sample {
  speaker: string;
  isPlaying: boolean;
  durationMs?: number;
  text?: string;
}

export interface MeetingLive {
  /** La première lecture n’est pas revenue. */
  isLoading: boolean;
  title: string;
  status: MeetingStatus | null;
  durationMs: number;
  notice: string | null;
  passages: readonly Passage[];
  speakers: readonly Speaker[];
  summary: Summary | null;
  /** L’extrait de voix qui joue. */
  sample: Sample | null;
  /** La lecture a échoué : le texte connu reste. */
  error: string | null;
  /** Elle a été supprimée. */
  isGone: boolean;
}

interface RawSegment {
  idx: number;
  startMs: number;
  endMs: number;
  text: string;
  speaker: number | null;
}
interface RawSpeaker {
  speaker: number;
  name: string;
  named: boolean;
}
interface RawMeeting {
  title: string;
  status: string;
  durationMs?: number | null;
  notice?: string | null;
  error?: string | null;
  segments: RawSegment[];
  speakers: RawSpeaker[];
  summary?: {
    summary: string;
    decisions: string[];
    actions: { task: string; owner?: string | null; due?: string | null }[];
  } | null;
}
interface RawVoices {
  status: string;
  notice?: string | null;
  speakers: RawSpeaker[];
  /** `[numéro du passage, début, locuteur]`. */
  passages: [number, number, number | null][];
}

const EMPTY: MeetingLive = {
  isLoading: true,
  title: "",
  status: null,
  durationMs: 0,
  notice: null,
  passages: [],
  speakers: [],
  summary: null,
  sample: null,
  error: null,
  isGone: false,
};

const voiceId = (speaker: number | null) => (speaker === null ? null : String(speaker));

/** Un passage sans son numéro de base : la séparation finale renumérote, l’instant reste. */
function toPassages(segments: readonly RawSegment[], known: readonly Passage[]): readonly Passage[] {
  const before = new Map(known.map((passage) => [passage.id, passage]));
  const seen = new Map<number, number>();
  const next = [...segments]
    .sort((a, b) => a.startMs - b.startMs || a.idx - b.idx)
    .map((segment): Passage => {
      // Le micro et la visio peuvent commencer au même instant.
      const rank = seen.get(segment.startMs) ?? 0;
      seen.set(segment.startMs, rank + 1);
      const id = rank ? `${segment.startMs}.${rank}` : `${segment.startMs}`;
      const speaker = voiceId(segment.speaker);
      const same = before.get(id);
      return same && same.speaker === speaker && same.text === segment.text && same.endMs === segment.endMs
        ? same
        : { id, startMs: segment.startMs, endMs: segment.endMs, text: segment.text, speaker };
    });
  return next.length === known.length && next.every((passage, index) => passage === known[index]) ? known : next;
}

function toSpeakers(raw: readonly RawSpeaker[], known: readonly Speaker[]): readonly Speaker[] {
  const next = raw.map(({ speaker, name, named }): Speaker => ({ id: String(speaker), name, isNamed: named }));
  const same = (a: Speaker, b: Speaker | undefined) => b?.id === a.id && b.name === a.name && b.isNamed === a.isNamed;
  return next.length === known.length && next.every((speaker, index) => same(speaker, known[index])) ? known : next;
}

function toSummary(raw: RawMeeting["summary"]): Summary | null {
  if (!raw) return null;
  return {
    text: raw.summary,
    decisions: raw.decisions,
    actions: raw.actions.map(({ task, owner, due }) => ({
      task,
      ...(owner ? { owner } : {}),
      ...(due ? { due } : {}),
    })),
  };
}

type Follow = {
  use: UseBoundStore<StoreApi<MeetingLive>>;
  /** Les passages, tels que la base les numérote. */
  raw: Map<number, RawSegment>;
  followers: number;
  stop?: () => void;
};

const follows = new Map<string, Follow>();

function followOf(id: string): Follow {
  let follow = follows.get(id);
  if (!follow) {
    follow = { use: create<MeetingLive>(() => EMPTY), raw: new Map(), followers: 0 };
    follows.set(id, follow);
  }
  return follow;
}

/** L’état de cette réunion ; il se remplit tant que quelqu’un la suit (`followMeeting`). */
export const meetingStore = (id: string) => followOf(id).use;

function start(id: string, follow: Follow): () => void {
  const { use, raw } = follow;
  let stopped = false;
  let reading: "all" | "voices" | null = null;
  let again: "all" | "voices" | null = null;
  /** Phrases arrivées pendant une lecture : elle ne les connaît peut-être pas. */
  let arrived: RawSegment[] = [];

  const readAll = async () => {
    const read = await invoke<RawMeeting>("meetings.get", { id });
    if (stopped) return;
    raw.clear();
    for (const segment of [...read.segments, ...arrived]) {
      if (!raw.has(segment.idx)) raw.set(segment.idx, segment);
    }
    use.setState((state) => ({
      isLoading: false,
      title: read.title,
      status: read.status,
      durationMs: read.durationMs ?? 0,
      notice: read.error ?? read.notice ?? null,
      passages: toPassages([...raw.values()], state.passages),
      speakers: toSpeakers(read.speakers, state.speakers),
      summary: toSummary(read.summary),
      error: null,
      isGone: false,
    }));
  };
  const readVoices = async () => {
    const read = await invoke<RawVoices>("meetings.speakers", { id });
    if (stopped) return;
    const known = read.passages.every(([idx, startMs]) => raw.get(idx)?.startMs === startMs);
    // Des passages coupés, retirés ou jamais reçus : leurs textes manquent ici.
    if (!known || read.passages.length < raw.size - arrived.length) return readAll();
    for (const [idx, , speaker] of read.passages) {
      const segment = raw.get(idx);
      if (segment && segment.speaker !== speaker) raw.set(idx, { ...segment, speaker });
    }
    use.setState((state) => ({
      status: read.status,
      notice: read.notice ?? null,
      passages: toPassages([...raw.values()], state.passages),
      speakers: toSpeakers(read.speakers, state.speakers),
      error: null,
    }));
  };
  /** Une lecture à la fois ; celles demandées pendant ce temps n’en font qu’une. */
  const read = (what: "all" | "voices") => {
    if (reading) {
      again = again === "all" ? "all" : what;
      return;
    }
    reading = what;
    arrived = [];
    (what === "all" || use.getState().isLoading ? readAll() : readVoices())
      .catch((error: unknown) => {
        if (!stopped) use.setState({ isLoading: false, error: errorMessage(error) });
      })
      .finally(() => {
        reading = null;
        const next = again;
        again = null;
        if (next && !stopped) read(next);
      });
  };

  const stops = [
    onNativeEvent("meetings:segment", (payload) => {
      const event = payload as { id: string; segment: RawSegment };
      if (event.id !== id) return;
      if (reading) arrived.push(event.segment);
      raw.set(event.segment.idx, event.segment);
      use.setState((state) => ({ passages: toPassages([...raw.values()], state.passages) }));
    }),
    onNativeEvent("meetings:changed", (payload) => {
      const event = payload as { id?: string; speakers?: boolean; progress?: number; deleted?: boolean };
      if (event.id !== id || event.progress !== undefined) return;
      if (event.deleted) use.setState({ isGone: true });
      else read(event.speakers ? "voices" : "all");
    }),
    onNativeEvent("meetings:sample", (payload) => {
      const event = payload as { id?: string; speaker?: number; playing: boolean; durationMs?: number; text?: string };
      if (event.id !== id || event.speaker === undefined) return;
      const speaker = String(event.speaker);
      if (event.playing) {
        const { durationMs, text } = event;
        const extra = { ...(durationMs ? { durationMs } : {}), ...(text ? { text } : {}) };
        use.setState({ sample: { speaker, isPlaying: true, ...extra } });
      } else {
        // La fin d’un extrait coupé par le suivant n’arrête pas le suivant.
        use.setState((state) => (state.sample?.speaker === speaker ? { sample: null } : state));
      }
    }),
    // Des événements perdus : une seule relecture, le texte reste affiché.
    onNativeEvent("events:lagged", () => read("all")),
  ];
  read("all");
  return () => {
    stopped = true;
    for (const stop of stops) stop();
  };
}

/** Suit cette réunion ; plusieurs vues partagent la même lecture. Rend de quoi arrêter. */
export function followMeeting(id: string): () => void {
  const follow = followOf(id);
  follow.followers += 1;
  follow.stop ??= start(id, follow);
  let isFollowing = true;
  return () => {
    if (!isFollowing) return;
    isFollowing = false;
    follow.followers -= 1;
    if (follow.followers > 0) return;
    follow.stop?.();
    follows.delete(id);
  };
}

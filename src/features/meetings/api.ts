/** Réunions : enregistrement, transcription, voix et compte rendu, servis par le cœur (`meetings.*`). */
import { invoke } from "../../lib/native";

export type MeetingStatus = "recording" | "importing" | "transcribing" | "diarizing" | "ready" | "failed";

export interface ActionItem {
  owner: string;
  task: string;
  due: string;
}

export interface MeetingSummary {
  summary: string;
  decisions: string[];
  actions: ActionItem[];
}

export interface MeetingRow {
  id: string;
  title: string;
  createdAt: string;
  source: "record" | "import";
  status: MeetingStatus;
  error: string | null;
  /** Ce qui a manqué (son du système, modèle, passages non transcrits), une phrase par ligne. */
  notice: string | null;
  durationMs: number;
  language: string;
  diarized: boolean;
  segments: number;
  speakers: number;
  /** Avancement du traitement en cours (séparation des voix), entre 0 et 1. */
  progress: number | null;
}

export interface Segment {
  idx: number;
  startMs: number;
  endMs: number;
  text: string;
  speaker: number | null;
}

export interface Speaker {
  speaker: number;
  name: string;
  named: boolean;
  voice: string | null;
  speechMs: number;
}

export interface Meeting extends Omit<MeetingRow, "segments" | "speakers"> {
  summary: MeetingSummary | null;
  segments: Segment[];
  speakers: Speaker[];
}

export interface SearchHit {
  meeting: string;
  title: string;
  kind: "title" | "segment" | "summary";
  segment: number | null;
  snippet: string;
  createdAt: string;
  startMs: number | null;
}

export interface Settings {
  model: string;
  language: string;
  systemAudio: boolean;
}

export interface TranscriptionLevel {
  id: string;
  label: string;
  bytes: number;
  summary: string;
  installed: boolean;
}

export interface LocalModel {
  model: string;
  sizeMb: number;
  status: "ready" | "missing" | "downloading" | "damaged";
  received: number | null;
  total: number | null;
  error: string | null;
  damaged?: string | null;
}

export interface Models {
  settings: Settings;
  transcription: {
    levels: TranscriptionLevel[];
    current: string | null;
    recommended: string;
    recommendedReason: string;
    downloading: { level: string; received: number; total: number } | null;
    error: { level: string; message: string } | null;
  };
  diarization: LocalModel;
}

export interface Voice {
  id: string;
  name: string;
  samples: number;
}

export interface Level {
  id: string;
  mic?: number;
  system?: number;
  elapsedMs: number;
}

export const api = {
  list: () => invoke<MeetingRow[]>("meetings.list"),
  get: (id: string) => invoke<Meeting>("meetings.get", { id }),
  transcript: (id: string) => invoke<{ text: string; title: string }>("meetings.transcript", { id }),
  search: (text: string) => invoke<SearchHit[]>("meetings.search", { text, limit: 200 }),
  models: () => invoke<Models>("meetings.models"),
  saveSettings: (settings: Settings) => invoke<Models>("meetings.settings.set", { settings }),
  downloadModel: (level: string) => invoke<Models>("meetings.model.download", { level }),
  downloadDiarization: () => invoke<LocalModel>("meetings.diarization.download"),
  start: (title?: string) => invoke<MeetingRow>("meetings.record.start", title ? { title } : {}),
  stop: () => invoke<MeetingRow>("meetings.record.stop"),
  import: (path: string) => invoke<MeetingRow>("meetings.import", { path }),
  rename: (id: string, title: string) => invoke<Meeting>("meetings.rename", { id, title }),
  remove: (id: string) => invoke<null>("meetings.delete", { id }),
  diarize: (id: string) => invoke<MeetingRow>("meetings.diarize", { id }),
  nameSpeaker: (id: string, speaker: number, name: string, remember: boolean) =>
    invoke<Meeting>("meetings.speaker.rename", { id, speaker, name, remember }),
  voices: () => invoke<Voice[]>("meetings.voices.list"),
  forgetVoice: (voice: string) => invoke<Voice[]>("meetings.voices.forget", { voice }),
  setSummary: (id: string, summary: MeetingSummary) => invoke<Meeting>("meetings.summary.set", { id, summary }),
  export: (id: string, format: "docx" | "pdf" | "md", path: string) =>
    invoke<{ path: string; bytes: number }>("meetings.export", { id, format, path }),
};

/** `01:05`, ou `1:02:05` au-delà d’une heure. */
export function clock(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  const two = (value: number) => String(value).padStart(2, "0");
  return seconds >= 3600
    ? `${Math.floor(seconds / 3600)}:${two(Math.floor(seconds / 60) % 60)}:${two(seconds % 60)}`
    : `${two(Math.floor(seconds / 60))}:${two(seconds % 60)}`;
}

export const STATUS_LABELS: Record<MeetingStatus, string> = {
  recording: "Enregistrement",
  importing: "Import",
  transcribing: "Transcription",
  diarizing: "Séparation des voix",
  ready: "Prête",
  failed: "Échec",
};

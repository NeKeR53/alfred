/** SDK : réunions et voix connues. */

import { useCallback, useEffect, useRef, useState } from "react";
import { request } from "./bridge";
import type { FileInfo } from "./files";
import { sameValue } from "./state";

// --- Réunions -------------------------------------------------------------------------------------------------

/** Une réunion enregistrée ou importée. */
export interface MeetingInfo {
  id: string;
  title: string;
  createdAt: string;
  source: "record" | "import";
  status: "recording" | "importing" | "transcribing" | "diarizing" | "ready" | "failed";
  error: string | null;
  notice: string | null;
  durationMs: number;
  language: string;
  diarized: boolean;
  segments: number;
  speakers: number;
  /** Avancement de la séparation des voix en cours, entre 0 et 1. */
  progress: number | null;
  /** Nombre de participants donné par l’utilisateur (`null` : inconnu) ; la séparation ne rend pas plus de voix. */
  participants: number | null;
  /** Personnes présentes (identifiants de `meetings.voices()`) ; seules leurs voix sont reconnues. Vide : rien de dit. */
  people: string[];
}

/**
 * Une réunion lue en entier : passages, locuteurs, compte rendu, et la transcription en texte. Le locuteur `-1` est
 * Alfred (AP-13, « Répondre en réunion ») : sa réponse dite dans la réunion, écrite en texte ; il ne se renomme pas et
 * n’a pas d’extrait de voix.
 */
export interface MeetingDetail extends Omit<MeetingInfo, "segments" | "speakers"> {
  segments: { idx: number; startMs: number; endMs: number; text: string; speaker: number | null }[];
  speakers: { speaker: number; name: string; named: boolean; voice: string | null; speechMs: number }[];
  summary: { summary: string; decisions: string[]; actions: { owner: string; task: string; due: string }[] } | null;
  /** Une ligne par passage : `[mm:ss] Locuteur : texte`. */
  transcript: string;
  /** La suite, préparée par Alfred à la fin : en cours, prête ou en panne. Absent : réunion d’avant. */
  followup?: "pending" | "ready" | "failed";
  /** Les actions qu’Alfred propose à l’utilisateur, cinq au plus. */
  proposals?: MeetingProposal[];
}

/** Une action proposée à la fin d’une réunion. */
export interface MeetingProposal {
  id: string;
  /** Ce qu’Alfred ferait. */
  text: string;
  detail: string;
  tag: string;
  /** Instant du passage d’où elle vient, en millisecondes. */
  at: number | null;
  /** L’utilisateur l’a clairement voulue. */
  sure: boolean;
  /** Elle envoie, réserve, achète, publie ou supprime. */
  outward: boolean;
  state: "proposed" | "accepted" | "done" | "failed" | "dismissed";
}

export interface MeetingHit {
  meeting: string;
  title: string;
  kind: "title" | "segment" | "summary";
  segment: number | null;
  /** Extrait, le texte trouvé entre crochets. */
  snippet: string;
  createdAt: string;
  startMs: number | null;
}

/** Réglages des réunions : modèle local de transcription, langue, son de l’ordinateur. */
export interface MeetingSettings {
  /**
   * Le modèle local de transcription d’Alfred (Réglages › Modèles › Voir, entendre, chercher), le même pour la dictée : le changer ici le
   * change partout. Vide : aucun n’est choisi.
   */
  model: string;
  language: string;
  systemAudio: boolean;
}

/** Modèles locaux des réunions et leur état (téléchargement compris). */
export interface MeetingModels {
  settings: MeetingSettings;
  transcription: {
    levels: { id: string; label: string; bytes: number; summary: string; installed: boolean }[];
    current: string | null;
    recommended: string;
    recommendedReason: string;
    downloading: { level: string; received: number; total: number } | null;
    error: { level: string; message: string } | null;
  };
  diarization: {
    model: string;
    sizeMb: number;
    status: "ready" | "missing" | "downloading" | "damaged";
    received: number | null;
    total: number | null;
    error: string | null;
  };
}

/** Niveau sonore d’une réunion en cours (0 à 1) et durée enregistrée. */
export interface MeetingLevel {
  id: string;
  mic?: number;
  system?: number;
  elapsedMs: number;
}

/**
 * Événement des réunions : `changed` (une réunion, `progress` de la séparation des voix, `speakers` : voix séparées en
 * direct pendant l’enregistrement, `models`, `voices`), `segment` (passage transcrit), `diarization-model`.
 */
export interface MeetingEvent {
  name: "changed" | "segment" | "diarization-model";
  payload: {
    id?: string;
    progress?: number;
    models?: boolean;
    voices?: boolean;
    speakers?: boolean;
    segment?: MeetingDetail["segments"][number];
  } | null;
}

/** Une voix connue (nommée avec « mémoriser »). */
export interface KnownVoice {
  id: string;
  name: string;
  /** Nombre de fois où la voix a été nommée ; le dernier nommage fait foi. */
  samples: number;
  /** Dernier changement de son empreinte (ISO 8601). */
  updatedAt: string;
  /** Réunion d’où vient l’empreinte, et son titre (`null` si la réunion est supprimée ou inconnue). */
  sourceMeeting: string | null;
  sourceTitle: string | null;
  /** Un extrait de la voix est gardé : `knownVoiceSample` le rend. */
  hasSample: boolean;
}

/** Quelques secondes de la voix d’un locuteur : PCM 16 bits mono en base64, à `sampleRate` Hz. */
export interface VoiceSample {
  startMs: number;
  endMs: number;
  sampleRate: number;
  pcm: string;
}

let voicePlayer: { context: AudioContext; source: AudioBufferSourceNode | null } | null = null;

/**
 * Joue un extrait de voix (`meetings.voiceSample`) par l’API Web Audio ; un extrait déjà en cours s’arrête. Rend quand
 * l’extrait est fini ou remplacé. À appeler sur un geste de l’utilisateur (le navigateur bloque le son sinon).
 */
export function playVoiceSample(sample: VoiceSample): Promise<void> {
  const bytes = Uint8Array.from(atob(sample.pcm), (c) => c.charCodeAt(0));
  const view = new DataView(bytes.buffer);
  const count = bytes.length >> 1;
  voicePlayer ??= { context: new AudioContext(), source: null };
  const player = voicePlayer;
  const buffer = player.context.createBuffer(1, Math.max(count, 1), sample.sampleRate);
  const channel = buffer.getChannelData(0);
  for (let i = 0; i < count; i++) channel[i] = view.getInt16(i * 2, true) / 32_768;
  player.source?.stop();
  const source = player.context.createBufferSource();
  source.buffer = buffer;
  source.connect(player.context.destination);
  player.source = source;
  return new Promise((resolve) => {
    source.onended = () => {
      if (player.source === source) player.source = null;
      resolve();
    };
    void player.context.resume();
    source.start();
  });
}

export interface MeetingWatch {
  cursor: number;
  events: MeetingEvent[];
  levels: Record<string, MeetingLevel>;
  /** Des événements ont été oubliés depuis `after` : relire ce qui est affiché. */
  lost: boolean;
}

/**
 * Les réunions de l’utilisateur : enregistrer (micro et son de l’ordinateur), importer, transcrire, séparer et nommer
 * les voix, rédiger le compte rendu, exporter. Lire demande l’accord « vos réunions » ; enregistrer ou modifier, en
 * plus, « enregistrer et modifier vos réunions ». La transcription et la séparation des voix tournent sur le poste ou
 * sur le service choisi dans les réglages de l’IA.
 */
export const meetings = {
  /** Toutes les réunions, la plus récente d’abord. */
  list(): Promise<MeetingInfo[]> {
    return request("meetings.list");
  },
  /** Une réunion en entier. */
  get(id: string): Promise<MeetingDetail> {
    return request("meetings.get", { id });
  },
  /** Recherche plein texte dans les titres, les transcriptions et les comptes rendus (20 résultats, 200 au plus). */
  search(text: string, limit?: number): Promise<MeetingHit[]> {
    return request("meetings.search", limit === undefined ? { text } : { text, limit });
  },
  /** Identifiant de la réunion en cours d’enregistrement, ou `null`. */
  recording(): Promise<string | null> {
    return request("meetings.recording");
  },
  /**
   * Commence l’enregistrement (une seule réunion à la fois) ; rend la réunion créée. `participants` (1 à 20), s’il est
   * connu : la séparation des voix ne rend pas plus de locuteurs. `people` : les voix enregistrées
   * (`meetings.voices()`) des personnes présentes ; seules elles sont reconnues, plus facilement.
   */
  start(title?: string, participants?: number, people?: string[]): Promise<MeetingInfo> {
    return request("meetings.start", {
      ...(title ? { title } : {}),
      ...(participants === undefined ? {} : { participants }),
      ...(people === undefined || people.length === 0 ? {} : { people }),
    });
  },
  /** Arrête l’enregistrement en cours ; la séparation des voix suit en arrière-plan. */
  stop(): Promise<MeetingInfo> {
    return request("meetings.stop");
  },
  /** Fait choisir des enregistrements sur le disque (audio ou vidéo, sans limite de taille) et les importe ; `[]` s’il annule. Page ou panneau seulement. */
  pick(): Promise<MeetingInfo[]> {
    return request("meetings.pick");
  },
  /** Importe un fichier audio ou vidéo déjà rangé dans le module (`useFileDrop`, 50 Mo au plus) ; rend la réunion créée. */
  import(file: string, title?: string): Promise<MeetingInfo> {
    return request("meetings.import", title ? { file, title } : { file });
  },
  rename(id: string, title: string): Promise<MeetingDetail> {
    return request("meetings.rename", { id, title });
  },
  /** Supprime la réunion ; son dossier part à la corbeille. */
  remove(id: string): Promise<void> {
    return request<void>("meetings.remove", { id });
  },
  /**
   * Prépare de nouveau la suite (compte rendu, actions proposées, entrée de la mémoire), après une panne par exemple.
   * Rend tout de suite la réunion, `followup` à `pending` ; `meetings.watch` annonce la fin.
   */
  followup(id: string): Promise<MeetingDetail> {
    return request("meetings.followup", { id });
  },
  /** Relance la séparation des voix. */
  diarize(id: string): Promise<MeetingInfo> {
    return request("meetings.diarize", { id });
  },
  /**
   * Donne le nombre de participants (1 à 20 ; `null` l’oublie) : la séparation ne rend pas plus de locuteurs. Une
   * réunion prête est séparée de nouveau ; pendant l’enregistrement, la passe suivante en tient compte.
   */
  setParticipants(id: string, count: number | null): Promise<MeetingDetail> {
    return request("meetings.setParticipants", { id, count });
  },
  /**
   * Donne les personnes présentes (identifiants de `meetings.voices()` ; `[]` : rien de dit). Seules leurs voix sont
   * reconnues. Une réunion prête est séparée de nouveau.
   */
  setPeople(id: string, people: string[]): Promise<MeetingDetail> {
    return request("meetings.setPeople", { id, people });
  },
  /** Nomme un locuteur ; `remember` garde sa voix pour la reconnaître ensuite. C’est une donnée biométrique : faux par défaut, vrai seulement quand l’utilisateur l’a accepté. */
  nameSpeaker(id: string, speaker: number, name: string, remember = false): Promise<MeetingDetail> {
    return request("meetings.nameSpeaker", { id, speaker, name, remember });
  },
  /**
   * Une tranche du son de la réunion, de `startMs` à `endMs` (60 s au plus), pour la réécouter : à lire tranche par
   * tranche, jamais toute la réunion d’un coup. `endMs` rendu : où la tranche s’arrête vraiment (plus tôt à la fin du son).
   */
  audio(id: string, startMs: number, endMs: number): Promise<VoiceSample> {
    return request("meetings.audio", { id, startMs, endMs });
  },
  /**
   * Quelques secondes de la voix d’un locuteur (le milieu de son plus long passage), pour la reconnaître à l’oreille.
   * `pcm` : PCM 16 bits mono en base64, à jouer avec `playVoiceSample`.
   */
  voiceSample(id: string, speaker: number): Promise<VoiceSample> {
    return request("meetings.voiceSample", { id, speaker });
  },
  /** Voix connues, par nom. */
  voices(): Promise<KnownVoice[]> {
    return request("meetings.voices");
  },
  /** Oublie une voix connue et son extrait (irréversible) ; rend les voix restantes. */
  forgetVoice(voice: string): Promise<KnownVoice[]> {
    return request("meetings.forgetVoice", { voice });
  },
  /**
   * L’extrait gardé d’une voix connue (pris là où elle a été nommée en dernier, il survit à la suppression de la
   * réunion), à jouer avec `playVoiceSample`. `startMs` vaut 0 et `endMs` sa durée. Erreur si `hasSample` est faux.
   */
  knownVoiceSample(voice: string): Promise<VoiceSample> {
    return request("meetings.knownVoiceSample", { voice });
  },
  /**
   * Renomme une voix connue, et ses locuteurs dans toutes les réunions ; rend les voix. Un nom déjà pris par une
   * autre voix est refusé (les deux voix ne fusionnent pas).
   */
  renameVoice(voice: string, name: string): Promise<KnownVoice[]> {
    return request("meetings.renameVoice", { voice, name });
  },
  /** Enregistre le compte rendu (rédigé par exemple avec `ai.oneShot` sur `get(id).transcript`). */
  setSummary(id: string, summary: NonNullable<MeetingDetail["summary"]>): Promise<MeetingDetail> {
    return request("meetings.setSummary", { id, summary });
  },
  /** Document de la réunion (compte rendu puis transcription), rangé comme fichier du module. */
  export(id: string, format: "docx" | "pdf" | "md"): Promise<FileInfo> {
    return request("meetings.export", { id, format });
  },
  /** Modèles locaux et réglages. */
  models(): Promise<MeetingModels> {
    return request("meetings.models");
  },
  saveSettings(settings: MeetingSettings): Promise<MeetingModels> {
    return request("meetings.saveSettings", { settings });
  },
  /**
   * Télécharge un modèle de transcription (Hugging Face) ; une fois là, il sert à toute la transcription d’Alfred.
   * L’avancement arrive par `watch` (`changed`, `models`).
   */
  downloadModel(level: string): Promise<MeetingModels> {
    return request("meetings.downloadModel", { level });
  },
  /** Télécharge le modèle de séparation des voix (événement `diarization-model`). */
  downloadDiarization(): Promise<MeetingModels["diarization"]> {
    return request("meetings.downloadDiarization");
  },
  /** Événements après `after` (0 : seulement le curseur) ; attend au plus `wait` secondes (25) qu’il en arrive. */
  watch(after: number, wait = 0): Promise<MeetingWatch> {
    return request("meetings.watch", { after, wait });
  },
};

/**
 * Suit les réunions tant que la page est affichée : `onEvent` reçoit chaque événement, et le hook rend le dernier
 * niveau sonore de chaque réunion qui s’enregistre. Des événements perdus (`lost`) donnent un `changed` sans `id` :
 * relire tout ce qui est affiché. Une lecture refusée ou en échec s’arrête et se dit (`error`) ; `retry` la relance.
 */
export function useMeetingsLive(onEvent: (event: MeetingEvent) => void): {
  levels: Record<string, MeetingLevel>;
  error: Error | undefined;
  retry: () => void;
} {
  const latest = useRef(onEvent);
  latest.current = onEvent;
  const [levels, setLevels] = useState<Record<string, MeetingLevel>>({});
  const [error, setError] = useState<Error | undefined>();
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let active = true;
    void (async () => {
      let cursor = 0;
      // Après une reprise, ce qui est affiché peut avoir vieilli : un premier `changed` le fait relire.
      let stale = attempt > 0;
      while (active) {
        try {
          const found = await meetings.watch(cursor, cursor === 0 ? 0 : 20);
          if (!active) return;
          setError(undefined);
          if (found.lost || stale) latest.current({ name: "changed", payload: null });
          stale = false;
          for (const event of found.events) latest.current(event);
          setLevels((current) => (sameValue(current, found.levels) ? current : found.levels));
          cursor = found.cursor;
        } catch (failure) {
          if (active) setError(failure instanceof Error ? failure : new Error(String(failure)));
          return;
        }
      }
    })();
    return () => {
      active = false;
    };
  }, [attempt]);
  const retry = useCallback(() => setAttempt((count) => count + 1), []);
  return { levels, error, retry };
}

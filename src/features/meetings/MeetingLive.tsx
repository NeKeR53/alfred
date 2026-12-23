/**
 * Une réunion à l’écran, dans une conversation ou en grand (`MeetingTranscript` de socle-ui) : elle se remplit seule,
 * sans tour d’agent. Le cadre et le titre s’affichent avant toute lecture ; `live.ts` tient la suite.
 */
import { useCallback, useEffect, useSyncExternalStore } from "react";
import { type MeetingPhase, MeetingTranscript, type SoundMeter } from "socle-ui";
import { useStore } from "zustand";
import { useT } from "../../i18n";
import { followMeeting, type MeetingStatus, meetingStore, nameSpeaker, playSample, stopRecording } from "./live";
import { meterOf } from "./meter";

function phaseOf(status: MeetingStatus | null): MeetingPhase {
  if (status === "recording") return "live";
  return status === "transcribing" || status === "diarizing" ? "separating" : "ready";
}

/** Vrai quand le micro ne donne plus de son : la vue ne se redessine qu’à ce changement, pas à chaque niveau. */
function useMuted(meter: SoundMeter): boolean {
  const subscribe = useCallback((listener: () => void) => meter.subscribe(listener), [meter]);
  return useSyncExternalStore(subscribe, () => meter.read().isMuted === true);
}

/** Une panne tient en une phrase ; la première est la plus utile. */
const firstLine = (text: string) => text.split("\n")[0] ?? text;

export interface MeetingLiveViewProps {
  id: string;
  variant?: "card" | "sheet";
  /** Connus avant la première lecture : la sortie de l’outil, ou l’état de la pastille. */
  title?: string;
  status?: MeetingStatus;
  view?: "summary" | "transcript";
  onExpand?: () => void;
  /** Demande le compte rendu à l’agent de cette conversation. */
  onSummary?: () => void;
  /** Il a été demandé, l’agent travaille. */
  isWriting?: boolean;
}

export function MeetingLiveView({
  id,
  variant = "card",
  title = "",
  status,
  view,
  onExpand,
  onSummary,
  isWriting = false,
}: MeetingLiveViewProps) {
  const t = useT().meetings;
  const meeting = useStore(meetingStore(id));
  const meter = meterOf(id);
  const isMuted = useMuted(meter);
  useEffect(() => followMeeting(id), [id]);

  const phase = phaseOf(meeting.status ?? status ?? null);
  const isLive = phase === "live";
  const alert = meeting.isGone ? t.gone : (meeting.refused ?? meeting.error ?? meeting.notice);
  const summary = meeting.summary ?? (isWriting ? "writing" : undefined);
  return (
    <MeetingTranscript
      title={meeting.title || title || t.untitled}
      phase={phase}
      passages={meeting.passages}
      speakers={meeting.speakers}
      variant={variant}
      knownNames={meeting.knownNames}
      {...(isLive ? { meter } : {})}
      {...(isLive && isMuted ? { mic: "muted" as const, micText: t.micSilent, otherText: t.othersHeard } : {})}
      {...(!isLive && meeting.durationMs ? { durationMs: meeting.durationMs } : {})}
      {...(alert ? { alert: firstLine(alert) } : {})}
      {...(summary ? { summary } : {})}
      {...(view ? { view } : {})}
      {...(isLive ? { onStop: () => stopRecording(id) } : {})}
      {...(onExpand ? { onExpand } : {})}
      {...(onSummary && phase === "ready" && meeting.passages.length ? { onSummary } : {})}
      {...(meeting.sample ? { sample: meeting.sample } : {})}
      onName={(speaker, name, keepVoice) => nameSpeaker(id, speaker, name, keepVoice)}
      onSample={(speaker, play, passage) => playSample(id, speaker, play, passage)}
    />
  );
}

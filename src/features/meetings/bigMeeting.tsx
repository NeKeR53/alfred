/** Les feuilles d’une réunion montrée en grand (`PreviewOverlay`), au centre de l’écran. */
import { MeetingTime, type PreviewSheet } from "socle-ui";
import { useStore } from "zustand";
import { useT } from "../../i18n";
import { meetingStore } from "./live";
import { MeetingLiveView } from "./MeetingLive";
import { meterOf } from "./meter";

export function useMeetingSheets(id: string, view: "transcript" | "summary"): PreviewSheet[] {
  const t = useT().meetings;
  const store = meetingStore(id);
  const title = useStore(store, (state) => state.title) || t.untitled;
  const isLive = useStore(store, (state) => state.status === "recording");
  const hasSummary = useStore(store, (state) => state.summary !== null);
  const transcript: PreviewSheet = {
    id,
    title,
    caption: isLive ? <MeetingTime meter={meterOf(id)} label={t.live} /> : t.transcript,
    fill: true,
    children: <MeetingLiveView id={id} variant="sheet" view="transcript" />,
  };
  if (!hasSummary) return [transcript];
  const summary: PreviewSheet = {
    id: `${id}:summary`,
    title,
    caption: t.summary,
    children: <MeetingLiveView id={id} variant="sheet" view="summary" />,
  };
  return view === "summary" ? [summary, transcript] : [transcript, summary];
}

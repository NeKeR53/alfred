import { lazy, Suspense } from "react";
import { useT } from "../../../i18n";
import { loadMeetingLive } from "../../meetings/api";
import { enlargeMeeting } from "../../pill/api";
import type { MeetingCardRef } from "../lib/meetingCards";
import { useConversationResources } from "./resources";

const MeetingLiveView = lazy(() => loadMeetingLive().then((module) => ({ default: module.MeetingLiveView })));

/** Réunions montrées par l’agent : elles se mettent à jour seules, pendant et après l’écoute. */
export function MeetingCards({
  cards,
  report,
}: {
  cards: readonly MeetingCardRef[];
  /** Dit un geste refusé, avec ce titre. */
  report: (title: string) => (error: unknown) => void;
}) {
  const t = useT().meetings;
  const { ask } = useConversationResources();
  return cards.map(({ meeting, title, status }) => (
    <Suspense key={meeting} fallback={null}>
      <MeetingLiveView
        id={meeting}
        title={title}
        {...(status ? { status } : {})}
        onExpand={() => void enlargeMeeting(meeting).catch(report(t.notEnlarged))}
        {...(ask ? { onSummary: () => void ask(t.askSummary(title || t.untitled)).catch(report(t.notAsked)) } : {})}
      />
    </Suspense>
  ));
}

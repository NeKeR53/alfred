import { lazy, Suspense } from "react";
import { useT } from "../../../i18n";
import type { MeetingCardRef } from "../lib/meetingCards";
import { slots } from "../slots";
import { useConversationResources } from "./resources";

const MeetingLiveView = lazy(() => slots.loadMeetingCard().then((card) => ({ default: card })));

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
        onExpand={() => void slots.enlargeMeeting(meeting).catch(report(t.notEnlarged))}
        {...(ask ? { onSummary: () => void ask(t.askSummary(title || t.untitled)).catch(report(t.notAsked)) } : {})}
      />
    </Suspense>
  ));
}

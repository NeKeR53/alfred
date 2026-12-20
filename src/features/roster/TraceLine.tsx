/**
 * Une trace d’échange entre agents dans le fil d’Alfred (AP-16) : une ligne repliée (`AgentMessage` de Socle), qui dit
 * qui écrit à qui et de quelle nature ; le texte se lit au dépli. Elle ne porte aucune réponse : elle ne réveille pas
 * Alfred.
 */
import { AgentMessage, type AgentMessageNature } from "socle-ui";
import { formatDateTimeShort } from "../agent/lib/delivery";
import type { AgentTrace, TraceKind } from "./traces";

const NATURE: Record<TraceKind, AgentMessageNature> = {
  question: "question",
  information: "info",
  answer: "answer",
  missionRequest: "task",
  missionReport: "answer",
};

export function TraceLine({ trace }: { trace: AgentTrace }) {
  return (
    <AgentMessage
      from={trace.fromName}
      to={trace.toName}
      // En gras : l’autre agent qu’Alfred.
      emphasis={trace.from === "alfred" ? "to" : "from"}
      nature={NATURE[trace.kind] ?? "info"}
      text={trace.text}
      time={formatDateTimeShort(trace.at)}
      dateTime={new Date(trace.at).toISOString()}
      defaultExpanded={false}
    />
  );
}

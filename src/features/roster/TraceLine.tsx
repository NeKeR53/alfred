/**
 * Une trace d’échange entre agents dans le fil d’Alfred (AP-16) : une ligne repliée (`AgentMessage` de Socle), qui dit
 * qui écrit à qui et de quelle nature ; le texte se lit au dépli. Elle ne porte aucune réponse : elle ne réveille pas
 * Alfred.
 */
import { AgentMessage, type AgentMessageNature } from "socle-ui";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { formatDateTimeShort } from "../agent/lib/delivery";
import { splitReport, splitSubject } from "../agent/model";
import { openThread } from "../agent/threadActions";
import { SaidMarkdown } from "../agent/transcript/SaidMarkdown";
import { ALFRED_AGENT } from "./store";
import type { AgentTrace, TraceKind } from "./traces";

const NATURE: Record<TraceKind, AgentMessageNature> = {
  question: "question",
  information: "info",
  answer: "answer",
  missionRequest: "task",
  missionReport: "answer",
  mission: "task",
  spoken: "info",
};

/** Le nom d’un autre agent mène à son fil ; un worker n’en a pas, Alfred y est déjà. */
const opensThread = (agent: string) => agent !== ALFRED_AGENT && agent !== "worker" && agent !== "user";

const open = (agent: string) =>
  void openThread(agent).catch((error: unknown) =>
    notify({ title: messages().shell.agentZone.notOpened, description: errorMessage(error), tone: "error" }),
  );

/**
 * Le texte au dépli. Une phrase dite porte son haut-parleur (AP-153) ; une réponse se lit sans ce qu’elle écrit pour
 * Alfred : sa phrase marquée, la ligne de sujet et le compte rendu de mission.
 */
function body(trace: AgentTrace, conversation: string, cwd: string) {
  if (trace.kind === "spoken")
    return <SaidMarkdown text={trace.text} say={trace.text} conversation={conversation} cwd={cwd} anywhere />;
  return trace.kind === "answer" ? splitReport(splitSubject(trace.text).text).text : trace.text;
}

export function TraceLine({ trace, conversation, cwd }: { trace: AgentTrace; conversation: string; cwd: string }) {
  return (
    <AgentMessage
      from={trace.fromName}
      to={trace.toName}
      // En gras : l’autre agent qu’Alfred.
      emphasis={trace.from === "alfred" && trace.kind !== "spoken" ? "to" : "from"}
      nature={NATURE[trace.kind] ?? "info"}
      text={body(trace, conversation, cwd)}
      {...(trace.source ? { delivery: trace.source } : {})}
      {...(opensThread(trace.from) ? { onOpenFrom: () => open(trace.from) } : {})}
      {...(opensThread(trace.to) ? { onOpenTo: () => open(trace.to) } : {})}
      time={formatDateTimeShort(trace.at)}
      dateTime={new Date(trace.at).toISOString()}
      // Ce qui vient d’être dit se lit sans rien ouvrir (AP-66).
      defaultExpanded={trace.kind === "spoken"}
    />
  );
}

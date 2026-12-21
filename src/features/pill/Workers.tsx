/**
 * Agents au travail, au-dessus de la pastille : leurs avatars côte à côte, dès qu’un agent autre qu’Alfred travaille
 * (seul, Alfred est déjà dans la pastille).
 */
import { Avatar, Stack } from "socle-ui";
import { useT } from "../../i18n";
import { AGENT_HUE, AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT } from "../roster/ids";
import { useActivities } from "./activities";

export function Workers() {
  const p = useT().pill;
  const workers = useActivities((state) => state.view.workers);
  if (!workers?.some((worker) => worker.id !== ALFRED_AGENT)) return null;
  return (
    <Stack direction="row" gap={4} role="group" aria-label={p.work.workers} data-test="agents-au-travail">
      {workers.map((worker) => (
        <Avatar
          key={worker.id}
          name={worker.name}
          size="sm"
          hue={AGENT_HUE}
          icon={<AgentIcon id={worker.id} size={14} />}
        />
      ))}
    </Stack>
  );
}

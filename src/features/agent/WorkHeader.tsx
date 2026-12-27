/** En-tête d’un travail ouvert au centre (AP-142) : retour au fil par le nom de l’agent, titre, durée. */
import { Button, Stack, Text } from "socle-ui";
import { useT } from "../../i18n";
import { AgentIcon } from "../roster/agentIcon";
import { ALFRED_AGENT, knownAgents, rosterStore } from "../roster/store";
import { agentName } from "./agentLabel";
import type { AgentTask } from "./harness";
import type { Conversation } from "./model";
import { closeWork } from "./openedWork";
import { useSeconds } from "./panel/TasksSection";

export function useWorkAgent(conversation: Conversation | undefined) {
  const id = conversation?.agent ?? ALFRED_AGENT;
  const agents = knownAgents(rosterStore.useStore((state) => state.data));
  const card = agents.find((agent) => agent.id === id);
  return { id, name: agentName(id, agents), icon: card?.icon, glyph: card?.glyph };
}

export function WorkTitle({ conversation, task }: { conversation: Conversation; task: AgentTask }) {
  const t = useT();
  const agent = useWorkAgent(conversation);
  return (
    <Stack as="span" direction="row" align="center" gap={8} data-test="work-title">
      <Button
        variant="subtle"
        size="sm"
        icon={<AgentIcon id={agent.id} icon={agent.icon} glyph={agent.glyph} size={16} />}
        aria-label={t.agent.tasks.back(agent.name)}
        onPress={closeWork}
      >
        {agent.name}
      </Button>
      <Text as="span" tone="muted">
        ›
      </Text>
      <Text as="span" weight="medium" truncate>
        {task.title}
      </Text>
    </Stack>
  );
}

/** « 1:42 » pendant le travail, « 3 min 08 » une fois fini. */
export function workDuration(ms: number, running: boolean): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(seconds / 60);
  const rest = String(seconds % 60).padStart(2, "0");
  if (running) return `${minutes}:${rest}`;
  return minutes ? `${minutes} min ${rest}` : `${seconds} s`;
}

/** Seule la durée se redessine chaque seconde. */
export function WorkClock({ task }: { task: AgentTask }) {
  const running = task.status === "running";
  const now = useSeconds(() => running);
  return (
    <Text as="span" tone={running ? "default" : "muted"} weight={running ? "strong" : "normal"} size="meta">
      {workDuration((task.endedAt ?? now) - task.startedAt, running)}
    </Text>
  );
}

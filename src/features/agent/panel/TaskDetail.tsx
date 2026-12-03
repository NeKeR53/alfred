import { useEffect, useState } from "react";
import { Accordion, ActivityGroup, Alert, Code } from "socle-ui";
import { type Activity, activityItems } from "../Activities";
import type { AgentTask, TaskActivity } from "../harness";
import type { Conversation } from "../model";
import { useAgents } from "../store";
import { AgentMarkdown } from "../transcript/AgentMarkdown";

/** Outil d’un sous-agent sous la forme d’une activité du fil ; laissé ouvert par une tâche finie, il est arrêté. */
export function turnActivity(task: AgentTask, { itemId, kind, ...activity }: TaskActivity): Activity {
  const left = task.status !== "running" && activity.status === "running";
  return {
    ...activity,
    kind: "activity",
    id: itemId,
    activityKind: kind,
    status: left ? "cancelled" : activity.status,
  };
}

/**
 * Sortie d’une commande, tant que son déroulé est déplié : chaque lecture (locale, bornée) ne répond que si la sortie
 * a changé ; la dernière reste affichée si la suivante échoue. Finie, la tâche porte la fin de sa sortie (`result`).
 */
function useTaskOutput(conversationId: string, task: AgentTask) {
  const read = useAgents((state) => state.taskOutput);
  const [text, setText] = useState<string>();
  const [error, setError] = useState<string>();
  const live = Boolean(task.output) && task.status === "running";
  useEffect(() => {
    if (!live) return;
    let open = true;
    const follow = async () => {
      let known: number | undefined;
      try {
        while (open) {
          const found = await read(conversationId, task.taskId, known);
          if (!open) return;
          known = found.size;
          setText(found.text);
          setError(undefined);
        }
      } catch (reason) {
        if (open) setError(reason instanceof Error ? reason.message : String(reason));
      }
    };
    void follow();
    return () => {
      open = false;
    };
  }, [conversationId, task.taskId, live, read]);
  return { text: task.result ?? text, error: live ? error : undefined };
}

/** Commande : ce qui a été lancé, puis la fin de sa sortie. */
function CommandDetail({ conversation, task }: { conversation: Conversation; task: AgentTask }) {
  const output = useTaskOutput(conversation.id, task);
  // Une commande qui bloque la réponse est une activité du fil : sa sortie y arrive au fil de l’eau.
  const activity = task.itemId
    ? conversation.turns
        .flatMap((turn) => turn.items)
        .find((item) => item.kind === "activity" && item.id === task.itemId)
    : undefined;
  const known = activity?.kind === "activity" ? activity : undefined;
  const command = task.detail ?? known?.detail;
  const text = (task.output ? output.text : (output.text ?? known?.content))?.trimEnd();
  return (
    <>
      {command && command !== task.title ? (
        <Code block label="Commande">
          {command}
        </Code>
      ) : null}
      {output.error ? <Alert tone="warning">{output.error}</Alert> : null}
      {text ? (
        <Code block label="Sortie">
          {text}
        </Code>
      ) : output.error ? null : (
        <span>{task.status === "running" ? "Pas encore de sortie" : "Aucune sortie"}</span>
      )}
    </>
  );
}

/** Sous-agent : sa mission, les outils qu’il appelle, son compte rendu. */
function AgentDetail({
  conversation,
  task,
  activities = [],
}: {
  conversation: Conversation;
  task: AgentTask;
  activities?: readonly TaskActivity[];
}) {
  return (
    <>
      {task.detail ? (
        <Accordion title="Mission">
          <AgentMarkdown text={task.detail} cwd={conversation.cwd} />
        </Accordion>
      ) : null}
      {activities.length ? (
        <ActivityGroup
          items={activities.flatMap((activity) => activityItems(turnActivity(task, activity)))}
          groupAbove={0}
          defaultExpanded
        />
      ) : null}
      {task.result ? (
        <AgentMarkdown text={task.result} cwd={conversation.cwd} />
      ) : task.status === "running" && !activities.length ? (
        <span>Aucun outil appelé pour l’instant</span>
      ) : null}
    </>
  );
}

/** Déroulé d’une tâche, au dépli de sa ligne. */
export function TaskDetail(props: {
  conversation: Conversation;
  task: AgentTask;
  activities?: readonly TaskActivity[];
}) {
  return props.task.kind === "agent" ? <AgentDetail {...props} /> : <CommandDetail {...props} />;
}

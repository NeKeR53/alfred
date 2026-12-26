/**
 * Travail d’un sous-agent, au centre à la place du fil (AP-142) : sa mission repliée, son texte et ses outils dans
 * l’ordre, en direct, puis son compte rendu.
 *
 * Chemin de chargement : la mission et ce que la session a déjà reçu s’affichent sans attendre ; le déroulé gardé sur
 * le disque se lit à l’ouverture (`agents.taskCourse`) et les complète. Lecture lente : squelette ; en panne : le dire
 * et « Réessayer », jamais un déroulé vide.
 */
import { useEffect, useState } from "react";
import {
  Accordion,
  ActivityGroup,
  Alert,
  ChatTranscript,
  EmptyState,
  Skeleton,
  SkeletonGroup,
  Stack,
  Text,
  WorkStatus,
} from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { type Activity, activityItems } from "./Activities";
import type { AgentTask, TaskActivity } from "./harness";
import type { Conversation } from "./model";
import { useAgents } from "./store";
import { type CourseItem, emptyCourse, mergeCourses, type TaskCourse } from "./taskCourse";
import { AgentMarkdown } from "./transcript/AgentMarkdown";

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

type TextItem = Extract<CourseItem, { type: "text" }>;
/** Un texte, ou les outils appelés à la suite. */
type Block = TextItem | { type: "tools"; itemId: string; tools: TaskActivity[] };

function blocksOf(items: readonly CourseItem[]): Block[] {
  const blocks: Block[] = [];
  for (const item of items) {
    const last = blocks.at(-1);
    if (item.type === "text") blocks.push(item);
    else if (last?.type === "tools") last.tools.push(item);
    else blocks.push({ type: "tools", itemId: item.itemId, tools: [item] });
  }
  return blocks;
}

export default function WorkView({ conversation, task }: { conversation: Conversation; task: AgentTask }) {
  const t = useT();
  const live = useAgents((state) => state.runtime[conversation.id]?.courses?.[task.taskId]);
  const [saved, setSaved] = useState<TaskCourse>();
  const [error, setError] = useState<string>();
  const [attempt, setAttempt] = useState(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: « Réessayer » relit.
  useEffect(() => {
    let open = true;
    void invoke<TaskCourse | null>("agents.taskCourse", { conversation: conversation.id, taskId: task.taskId }).then(
      (found) => open && setSaved(found?.items ? found : emptyCourse),
      (reason) => open && setError(errorMessage(reason)),
    );
    return () => {
      open = false;
    };
  }, [conversation.id, task.taskId, attempt]);

  const running = task.status === "running";
  const course = saved ? mergeCourses(saved, live) : (live ?? emptyCourse);
  const blocks = blocksOf(course.items);
  const last = blocks.at(-1);
  // Le dernier texte est le compte rendu : il ne se lit qu’une fois.
  const lastText = blocks.filter((block) => block.type === "text").at(-1);
  const report =
    !running && task.result?.trim() && task.result.trim() !== lastText?.content.trim() ? task.result : undefined;
  const loading = !saved && !error;

  return (
    <ChatTranscript label={task.title} scrollKey={`work:${conversation.id}:${task.taskId}`} isWorking={running}>
      {task.detail ? (
        <Accordion key="mission" title={t.agent.tasks.mission}>
          <AgentMarkdown text={task.detail} cwd={conversation.cwd} />
        </Accordion>
      ) : null}
      {course.cut ? (
        <Text key="cut" tone="muted" size="meta">
          {t.agent.omittedStart}
        </Text>
      ) : null}
      {error ? (
        <Alert
          key="unreadable"
          tone="danger"
          title={t.agent.tasks.courseUnreadable}
          action={{
            label: t.common.retry,
            onPress: () => {
              setError(undefined);
              setAttempt((count) => count + 1);
            },
          }}
        >
          {error}
        </Alert>
      ) : null}
      {loading && !blocks.length ? (
        <SkeletonGroup key="loading" label={t.agent.chat.loading}>
          <Stack gap={8}>
            <Skeleton width="60%" />
            <Skeleton />
            <Skeleton width="40%" />
          </Stack>
        </SkeletonGroup>
      ) : null}
      {blocks.map((block) =>
        block.type === "text" ? (
          <AgentMarkdown
            key={`text:${block.itemId}`}
            text={block.cut ? `${t.agent.omittedStart}\n${block.content}` : block.content}
            cwd={conversation.cwd}
          />
        ) : (
          <ActivityGroup
            key={`tools:${block.itemId}`}
            items={block.tools.flatMap((tool) => activityItems(turnActivity(task, tool)))}
            isRunning={running && block === last}
            {...(running && block === last ? { startedAt: task.startedAt } : {})}
            defaultExpanded
          />
        ),
      )}
      {/* Un groupe en cours dit déjà que le travail avance. */}
      {running && last?.type !== "tools" ? (
        <WorkStatus key="status" phase={last ? "writing" : "thinking"} startedAt={task.startedAt} />
      ) : null}
      {report ? <AgentMarkdown key="report" text={report} cwd={conversation.cwd} /> : null}
      {task.status === "failed" || task.status === "stopped" ? (
        <Alert key="ended" tone={task.status === "failed" ? "danger" : "warning"}>
          {t.agent.tasks.agentStatus[task.status]}
        </Alert>
      ) : null}
      {!running && !loading && !error && !blocks.length && !task.result ? (
        <EmptyState key="none" title={t.agent.tasks.noCourse} description={t.agent.tasks.noCourseDescription} />
      ) : null}
    </ChatTranscript>
  );
}

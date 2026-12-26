import { useEffect, useState } from "react";
import { Alert, Button, ChatPage, Code, EmptyState, LogViewer, Modal, Skeleton } from "socle-ui";
import { messages, useT } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import { formatDuration } from "../../journal/lines";
import type { AgentTask } from "../harness";
import type { Conversation } from "../model";
import { useAgents } from "../store";
import { Transcript } from "../Transcript";

/** Conversation d’un délégué, d’après sa tâche. */
const delegateOf = (task: AgentTask) =>
  task.taskId.startsWith("delegue:") ? task.taskId.slice("delegue:".length) : undefined;

/**
 * Sortie d’une commande, tant que sa modale est ouverte : chaque lecture (locale, bornée) ne répond que si la sortie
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
      while (open) {
        const found = await read(conversationId, task.taskId, known);
        if (!open) return;
        known = found.size;
        setText(found.text);
        setError(undefined);
      }
    };
    void follow().catch((reason) => {
      if (open) setError(errorMessage(reason));
    });
    return () => {
      open = false;
    };
  }, [conversationId, task.taskId, live, read]);
  return { text: task.result ?? text, error: live ? error : undefined };
}

/** Console d’une commande : ce qui a été lancé, puis sa sortie, suivie en direct. */
function CommandConsole({ conversation, task }: { conversation: Conversation; task: AgentTask }) {
  const t = useT();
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
  const lines = text ? text.split("\n") : [];
  const running = task.status === "running";
  return (
    <>
      {command ? (
        <Code block label={t.agent.tasks.command}>
          {command}
        </Code>
      ) : null}
      {output.error ? <Alert tone="warning">{output.error}</Alert> : null}
      <LogViewer
        label={t.agent.tasks.outputOf(task.title)}
        lines={lines}
        live={running}
        wrap
        empty={running ? undefined : <EmptyState title={t.agent.tasks.noOutput} />}
      />
    </>
  );
}

/** Délégué : sa conversation, telle qu’elle avance, en lecture. */
function DelegateConversation({ id }: { id: string }) {
  const t = useT();
  const conversation = useAgents((state) => state.loaded[id]);
  const runtime = useAgents((state) => state.runtime[id]) ?? IDLE;
  const ensureLoaded = useAgents((state) => state.ensureLoaded);
  const loadError = useAgents((state) => state.loadError);
  useEffect(() => void ensureLoaded(id), [ensureLoaded, id]);
  if (conversation)
    return (
      <ChatPage>
        <Transcript conversation={conversation} runtime={runtime} />
      </ChatPage>
    );
  return loadError ? (
    <EmptyState
      title={t.agent.tasks.unreadable}
      description={loadError}
      action={<Button onPress={() => void ensureLoaded(id)}>{t.common.retry}</Button>}
    />
  ) : (
    <Skeleton shape="rect" height={240} />
  );
}

const IDLE = { status: "idle" as const, approvals: [], questions: [], queued: [] };

function taskState(task: AgentTask): string {
  const t = messages().agent.tasks;
  const kind = task.kind === "agent" ? t.agentKind : t.command;
  if (task.status === "running") return `${kind} · ${t.running}`;
  const label = (task.kind === "agent" ? t.agentStatus : t.commandStatus)[task.status];
  return `${kind} · ${label} · ${formatDuration((task.endedAt ?? task.startedAt) - task.startedAt)}`;
}

/** Modale d’une tâche : la console d’une commande ou la conversation d’un délégué. Un sous-agent s’ouvre au centre. */
export function TaskModal({
  conversation,
  task,
  onStop,
  onOpenConversation,
  onClose,
}: {
  conversation: Conversation;
  task: AgentTask;
  onStop: () => Promise<void>;
  onOpenConversation: (id: string) => void;
  onClose: () => void;
}) {
  const t = useT();
  const delegate = delegateOf(task);
  const [stopping, setStopping] = useState(false);
  const stoppable = task.stoppable && task.status === "running";
  return (
    <Modal
      isOpen
      size={delegate ? "xl" : "lg"}
      title={task.title}
      description={taskState(task)}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          {stoppable ? (
            <Button
              isPending={stopping}
              onPress={() => {
                setStopping(true);
                void onStop().finally(() => setStopping(false));
              }}
            >
              {t.agent.tasks.stop}
            </Button>
          ) : null}
          {delegate ? (
            <Button
              onPress={() => {
                onClose();
                onOpenConversation(delegate);
              }}
            >
              {t.agent.tasks.openConversation}
            </Button>
          ) : null}
          <Button variant="primary" onPress={onClose}>
            {t.common.close}
          </Button>
        </>
      }
    >
      {delegate ? <DelegateConversation id={delegate} /> : <CommandConsole conversation={conversation} task={task} />}
    </Modal>
  );
}

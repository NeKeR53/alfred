import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { SocleProvider } from "socle-ui";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AgentTask, TaskOutput } from "../harness";
import type { Conversation } from "../model";
import { useAgents } from "../store";
import { TaskDetail } from "./TaskDetail";
import { SHOWN_FINISHED, tasksSection } from "./TasksSection";

const conversation = { id: "c1", cwd: "/espace", turns: [] } as unknown as Conversation;
const task = (extra: Partial<AgentTask> = {}): AgentTask => ({
  taskId: "b1",
  kind: "command",
  title: "Serveur",
  detail: "npm run dev",
  background: true,
  status: "running",
  startedAt: Date.now() - 10_000,
  stoppable: true,
  output: true,
  ...extra,
});
const show = (node: React.ReactNode) => render(<SocleProvider>{node}</SocleProvider>);

beforeEach(() => vi.useFakeTimers({ shouldAdvanceTime: true }));
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("une sortie qui ne répond jamais laisse voir la commande, et une seule lecture part", async () => {
  const read = vi.fn(() => new Promise<TaskOutput>(() => undefined));
  useAgents.setState({ taskOutput: read });
  show(<TaskDetail conversation={conversation} task={task()} />);
  expect(screen.getByText("npm run dev")).toBeInTheDocument();
  await act(() => vi.advanceTimersByTimeAsync(20_000));
  expect(read).toHaveBeenCalledTimes(1);
});

it("une lecture en échec se dit et garde la dernière sortie ; replié, plus rien ne se lit", async () => {
  const read = vi
    .fn()
    .mockResolvedValueOnce({ text: "prêt", size: 5 })
    .mockRejectedValue(new Error("Sortie illisible"));
  useAgents.setState({ taskOutput: read });
  const view = show(<TaskDetail conversation={conversation} task={task()} />);
  expect(await screen.findByText("prêt")).toBeInTheDocument();
  expect(read).toHaveBeenLastCalledWith("c1", "b1", 5);
  expect(await screen.findByText("Sortie illisible")).toBeInTheDocument();
  expect(screen.getByText("prêt")).toBeInTheDocument();
  const before = read.mock.calls.length;
  view.unmount();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(read).toHaveBeenCalledTimes(before);
});

it("une commande finie montre la fin de sa sortie sans rien lire", async () => {
  const read = vi.fn();
  useAgents.setState({ taskOutput: read });
  show(<TaskDetail conversation={conversation} task={task({ status: "completed", result: "fini" })} />);
  expect(screen.getByText("fini")).toBeInTheDocument();
  expect(read).not.toHaveBeenCalled();
});

it("cinq cents tâches finies : toutes comptées, les plus récentes listées", async () => {
  const tasks = Array.from({ length: 500 }, (_, index) =>
    task({
      taskId: `b${index}`,
      title: `Tâche ${index}`,
      status: index % 5 ? "completed" : "failed",
      endedAt: index + 1,
    }),
  );
  const section = tasksSection(tasks, Date.now(), {
    conversation,
    onStop: async () => undefined,
    onOpen: () => undefined,
  });
  show(section?.content);
  const summary = screen.getByRole("button", { name: /500 terminées/ });
  expect(summary).toHaveTextContent("100 en échec");
  fireEvent.click(summary);
  await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(SHOWN_FINISHED));
  expect(screen.getByText("Tâche 499")).toBeInTheDocument();
});

it("un délégué se déplie sur sa conversation", () => {
  const onOpen = vi.fn();
  const section = tasksSection(
    [task({ taskId: "delegue:d1", kind: "agent", title: "Notes", detail: undefined })],
    Date.now(),
    {
      conversation,
      onStop: async () => undefined,
      onOpen,
    },
  );
  show(section?.content);
  fireEvent.click(screen.getByRole("button", { name: "Notes" }));
  fireEvent.click(screen.getByText("Ouvrir la conversation"));
  expect(onOpen).toHaveBeenCalledWith("d1");
});

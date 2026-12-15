import { expect, it } from "vitest";
import type { AgentTask, TaskActivity } from "../harness";
import type { ConversationHeader } from "../model";
import { delegateTasks, shownTasks, taskStep } from "./TasksSection";

const header = (id: string, extra: Partial<ConversationHeader>) =>
  ({ id, title: `${id} · délégué`, createdAt: 1000, updatedAt: 5000, ...extra }) as ConversationHeader;

it("montre les délégués d’une coordinatrice comme tâches de fond de sa conversation", () => {
  const conversations = [
    header("notes", { parent: "coord" }),
    header("contacts", { parent: "coord" }),
    header("ailleurs", { parent: "autre" }),
    header("coord", {}),
  ];
  const states = { notes: "working", contacts: "error" } as const;
  const tasks = delegateTasks(conversations, "coord", (id) => states[id as keyof typeof states] ?? "idle");
  expect(tasks.map((task) => [task.title, task.status, task.kind])).toEqual([
    ["notes · délégué", "running", "agent"],
    ["contacts · délégué", "failed", "agent"],
  ]);
  expect(tasks[1]?.endedAt).toBe(5000);
  const shown = shownTasks(tasks, 6000);
  expect(shown.running.map((task) => task.title)).toEqual(["notes · délégué"]);
  expect(shown.finished.map((task) => [task.title, task.status])).toEqual([["contacts · délégué", "failed"]]);
});

it("dit l’étape d’un sous-agent : son outil en cours, sinon le dernier ; rien une fois fini", () => {
  const task = { taskId: "a1", kind: "agent", title: "Relire", status: "running" } as AgentTask;
  const read = {
    itemId: "t1",
    kind: "command",
    title: "Commande",
    detail: "cat a.txt",
    status: "running",
  } as TaskActivity;
  const done = { ...read, itemId: "t2", detail: "ls", status: "completed" } as TaskActivity;
  expect(taskStep(task, [])).toBeUndefined();
  expect(taskStep(task, [read, done])).toBe("Exécuté cat a.txt");
  expect(taskStep(task, [{ ...read, status: "completed" }, done])).toBe("Exécuté ls");
  expect(taskStep({ ...task, status: "completed" }, [done])).toBeUndefined();
});

it("dit à qui est confiée une tâche portée par un module : harnais, modèle, module et secret", () => {
  const conversations = [
    header("export", {
      parent: "coord",
      entrusted: { provider: "opencode", model: "ollama/qwen3", module: "Notes" },
    }),
    header("paie", { parent: "coord", entrusted: { provider: "codex", module: "RH", secret: true } }),
    header("libre", { parent: "coord" }),
  ];
  const tasks = delegateTasks(conversations, "coord", () => "working");
  expect(tasks.map((task) => task.title)).toEqual([
    "Tâche confiée à OpenCode · ollama/qwen3 (module Notes) · export",
    "Tâche confiée à Codex · modèle par défaut (module RH, secret) · paie",
    "libre · délégué",
  ]);
});

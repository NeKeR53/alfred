import { expect, it } from "vitest";
import { backgroundTasksOf } from "./backgroundTasks";
import type { AgentTask } from "./harness";

const task = (taskId: string, extra: Partial<AgentTask>): AgentTask => ({
  taskId,
  kind: "agent",
  title: taskId,
  background: true,
  status: "running",
  startedAt: 1,
  stoppable: true,
  ...extra,
});

it("liste les sous-agents et commandes de fond avec ce que fait chacun (AP-87)", () => {
  const tasks = {
    fini: task("fini", { status: "completed", startedAt: 1, endedAt: 9, result: "ok" }),
    tard: task("tard", { startedAt: 5 }),
    tot: task("tot", { startedAt: 2 }),
    serveur: task("serveur", { kind: "command", startedAt: 3 }),
    // Une commande qui bloque la réponse n’est pas une tâche de fond.
    ls: task("ls", { kind: "command", background: false }),
  };
  const outil = { itemId: "o", kind: "command", title: "Lire", status: "completed" } as never;
  const listed = backgroundTasksOf({ tasks, taskActivities: { tot: [outil] } });
  expect(listed.map((item) => item.taskId)).toEqual(["tot", "serveur", "tard", "fini"]);
  expect(listed[0].activities).toEqual([outil]);
  expect(listed[2].activities).toEqual([]);
  expect(backgroundTasksOf(undefined)).toEqual([]);
});

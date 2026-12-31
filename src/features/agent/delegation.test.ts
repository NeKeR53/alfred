import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => {
  const agents = {
    loaded: {} as Record<
      string,
      { id: string; provider: string; coordinator?: boolean; archived: boolean; turns?: Record<string, unknown>[] }
    >,
    headers: [] as Record<string, unknown>[],
    runtime: {} as Record<string, { status?: string; queued: { id: string }[] }>,
    create: vi.fn((options: Record<string, unknown>) => ({ id: `delegue-${String(options.title)}`, ...options })),
    update: vi.fn(),
    send: vi.fn(async (..._args: unknown[]) => undefined),
    ensureLoaded: vi.fn(async () => undefined),
    cancel: vi.fn(async () => undefined),
    archive: vi.fn(async () => undefined),
    unqueue: vi.fn(),
    sendQueuedNow: vi.fn(async () => undefined),
  };
  const waitForTurn = vi.fn(async (): Promise<Record<string, unknown>> => ({ status: "done", items: [] }));
  return { invoke: vi.fn(), agents, waitForTurn };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: mocks.invoke,
}));
vi.mock("./turnWaits", () => ({ waitForTurn: mocks.waitForTurn }));
vi.mock("./threadSearch", () => ({ ensureThreadIn: async (_agents: unknown, agent: string) => `fil-${agent}` }));

import { useNotifications } from "../../shell/notifications";
import {
  RELAUNCH_MESSAGE,
  RESUME_MESSAGE,
  RETURN_CONTRACT,
  runReadyTasks as runReadyTasksOf,
  stopDelegates as stopDelegatesOf,
  stopEntrusted as stopEntrustedOf,
} from "./delegation";
import { listModels } from "./harness";
import { INTERFACE_ID } from "./harness/native";
import { modelChoiceLabel } from "./panel/agentPreferences";
import type { AgentStore } from "./storeTypes";

const store = { getState: () => mocks.agents, subscribe: () => () => undefined } as unknown as AgentStore;
const runReadyTasks = () => runReadyTasksOf(store);
const stopDelegates = (coordinator: string) => stopDelegatesOf(store, coordinator);
const stopEntrusted = (coordinator: string) => stopEntrustedOf(store, coordinator);

/** Une tâche prête, telle que `agents.tasks.claim` la rend. */
const claimed = (harness: Record<string, unknown>) => ({
  id: crypto.randomUUID(),
  coordinator: "coord",
  key: "documents",
  goal: "Base documentaire",
  cwd: "/espace",
  autonomy: "workspace",
  ...harness,
});

const launch = async (harness: Record<string, unknown>) => {
  mocks.invoke.mockImplementation(async (command: string) => {
    if (command === "agents.tasks.claim") return [claimed(harness)];
    if (command === "agents.tasks.report") return { coordinator: "coord", message: "Rapport" };
    return null;
  });
  await runReadyTasks();
  const [options] = mocks.agents.create.mock.calls[0] ?? [];
  const [, patch] = mocks.agents.update.mock.calls.find(([, change]) => "parent" in change) ?? [];
  return { options, patch };
};

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.agents.create.mockClear();
  mocks.agents.update.mockClear();
  mocks.agents.send.mockClear();
  mocks.agents.cancel.mockClear();
  mocks.agents.archive.mockClear();
  mocks.agents.unqueue.mockClear();
  mocks.agents.runtime = {};
  mocks.agents.headers = [];
  mocks.waitForTurn.mockReset();
  mocks.waitForTurn.mockImplementation(async () => ({ status: "done", items: [] }));
  mocks.agents.loaded = { coord: { id: "coord", provider: "codex", coordinator: true, archived: true } };
});

describe("conversation d’un délégué", () => {
  it("prend le harnais, le modèle et l’effort de la coordinatrice", async () => {
    const { options, patch } = await launch({ provider: "claude", model: "opus", effort: "high", inherited: true });
    expect(options).toMatchObject({ title: "documents · délégué", provider: "claude", model: "opus", effort: "high" });
    expect(patch).toStrictEqual({ parent: "coord", taskKey: "documents", model: "opus", effort: "high" });
    // Sous la saisie du délégué, la page Agent affiche ce modèle, et non « Claude Code · modèle par défaut ».
    expect(modelChoiceLabel({ ...options, ...patch }, await listModels("claude", "/espace"))).toBe("Opus · élevé");
  });

  it("garde le modèle par défaut du CLI repris de la coordinatrice, sans les choix des réglages", async () => {
    const { options, patch } = await launch({ provider: "claude", model: null, effort: null, inherited: true });
    expect(options).not.toHaveProperty("model");
    // Le modèle et l’effort par défaut du réglage, posés par `create`, sont effacés.
    expect(patch).toStrictEqual({ parent: "coord", taskKey: "documents", model: undefined, effort: undefined });
  });

  it("prend ce que la tâche précise ; le reste suit les choix des réglages", async () => {
    const { options, patch } = await launch({ provider: "claude", model: "sonnet", effort: null, inherited: false });
    expect(options).toMatchObject({ provider: "claude", model: "sonnet" });
    expect(options).not.toHaveProperty("effort");
    expect(patch).toStrictEqual({ parent: "coord", taskKey: "documents" });
  });

  it("prend tel quel le modèle du module d’une tâche portée par un module, et le montre à la coordinatrice", async () => {
    const { options, patch } = await launch({
      provider: "opencode",
      model: "ollama/qwen3",
      effort: null,
      inherited: true,
      module: "rh",
      moduleName: "RH",
      secret: true,
    });
    expect(options).toMatchObject({ provider: "opencode", model: "ollama/qwen3" });
    expect(patch).toStrictEqual({
      parent: "coord",
      taskKey: "documents",
      model: "ollama/qwen3",
      effort: undefined,
      entrusted: { provider: "opencode", model: "ollama/qwen3", module: "RH", secret: true },
    });
  });

  it("reprend au moins le harnais de la coordinatrice quand Rust ne le connaît pas", async () => {
    const { options } = await launch({ provider: null, model: null, inherited: false });
    expect(options).toMatchObject({ provider: "codex" });
  });
});

/** Tâche à reprendre ou à rendre, telle que `agents.tasks.claim` la rend, et les appels faits à Rust. */
const resume = async (
  task: Record<string, unknown>,
  answer: Record<string, unknown> = { coordinator: "coord", message: "Rapport" },
) => {
  const reports: Record<string, unknown>[] = [];
  mocks.invoke.mockImplementation(async (command: string, args: Record<string, unknown>) => {
    if (command === "agents.tasks.claim") return [{ ...claimed({}), conversation: "d1", launch: "resume", ...task }];
    if (command === "agents.tasks.report") {
      reports.push(args);
      return answer;
    }
    return null;
  });
  await runReadyTasks();
  return reports;
};

const turn = (status: string, content = "") => ({
  id: "t1",
  status,
  user: { text: "Base documentaire", attachments: [], contexts: [] },
  items: content ? [{ kind: "message", id: "m1", content }] : [],
  startedAt: 1,
});

describe("tâche interrompue (session du délégué fermée avant son rapport)", () => {
  it("réclame les tâches pour cette interface, avec celles qu’elle fait déjà avancer", async () => {
    mocks.invoke.mockResolvedValue([]);
    await runReadyTasks();
    expect(mocks.invoke).toHaveBeenCalledWith("agents.tasks.claim", { owner: INTERFACE_ID, busy: [], listening: [] });
  });

  it("reprend le délégué dans sa conversation, avec le message de reprise, puis rend son contrat", async () => {
    mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: false, turns: [turn("cancelled")] };
    const reports = await resume({});
    expect(mocks.agents.create).not.toHaveBeenCalled();
    expect(mocks.agents.send).toHaveBeenCalledWith("d1", {
      text: `${RESUME_MESSAGE}\n\n${RETURN_CONTRACT}`,
      attachments: [],
      contexts: [],
    });
    expect(reports).toHaveLength(1);
  });

  it("rend le contrat d’un délégué qui avait fini, sans le relancer", async () => {
    const done = 'Fait.\n```json\n{ "status": "success", "summary": "Base prête" }\n```';
    mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: false, turns: [turn("done", done)] };
    const reports = await resume({});
    expect(mocks.agents.send).not.toHaveBeenCalledWith("d1", expect.anything());
    expect(reports[0]).toMatchObject({ contract: { status: "success", summary: "Base prête" } });
  });

  it("rend la tâche en échec quand la conversation du délégué est archivée", async () => {
    mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: true, turns: [turn("cancelled")] };
    const reports = await resume({});
    expect(mocks.agents.send).not.toHaveBeenCalledWith("d1", expect.anything());
    expect(reports[0]).toMatchObject({ contract: { status: "failed" } });
  });

  it("dépose dans la coordinatrice le rapport d’une tâche qui a épuisé ses reprises", async () => {
    mocks.agents.loaded.coord.archived = false;
    mocks.agents.loaded.coord.turns = [turn("done")];
    const reports = await resume({ launch: "report", message: "Rapport de la tâche déléguée « documents » : failed." });
    expect(reports).toHaveLength(0);
    expect(mocks.agents.send).toHaveBeenCalledWith(
      "coord",
      { text: "Rapport de la tâche déléguée « documents » : failed.", attachments: [], contexts: [] },
      expect.objectContaining({ messageId: expect.stringMatching(/^task:/) }),
    );
  });

  it.each([
    ["dictée dans la page Agent", { spoken: true, contexts: [] }],
    ["dite à la pastille", { contexts: [{ id: "v", title: "Demande vocale", text: "…" }] }],
  ])("un travail demandé à la voix (%s) a sa réponse à voix haute, même après un premier rapport", async (_, user) => {
    const typed = { text: "", attachments: [], contexts: [] };
    mocks.agents.loaded.coord.archived = false;
    mocks.agents.loaded.coord.turns = [
      { ...turn("done"), id: "ancien", user: typed },
      { ...turn("done"), id: "demande", user: { ...typed, ...user } },
      { ...turn("done"), id: "task:autre:1", user: typed },
      { ...turn("done"), id: "relance", user: { ...typed, contexts: [{ id: "verify-1", title: "", text: "" }] } },
    ];
    await resume({ launch: "report", message: "Rapport" });
    expect(mocks.agents.send).toHaveBeenCalledWith(
      "coord",
      expect.objectContaining({
        spoken: true,
        contexts: [expect.objectContaining({ title: "Demande vocale", hidden: true })],
      }),
      expect.anything(),
    );
  });

  it("une demande tapée après une demande vocale garde un rapport muet", async () => {
    const typed = { text: "", attachments: [], contexts: [] };
    mocks.agents.loaded.coord.archived = false;
    mocks.agents.loaded.coord.turns = [
      { ...turn("done"), id: "voix", user: { ...typed, spoken: true } },
      { ...turn("done"), id: "ecrit", user: typed },
    ];
    await resume({ launch: "report", message: "Rapport" });
    expect(mocks.agents.send.mock.calls.at(-1)?.[1]).toEqual({ text: "Rapport", attachments: [], contexts: [] });
  });

  it("Alfred ne rend pas compte à voix haute d’un travail demandé au clavier (AP-134)", async () => {
    mocks.agents.loaded.coord.archived = false;
    Object.assign(mocks.agents.loaded.coord, { thread: true, agent: "alfred", turns: [turn("done")] });
    await resume({ launch: "report", message: "Rapport" });
    expect(mocks.agents.send.mock.calls.at(-1)?.[1]).toEqual({ text: "Rapport", attachments: [], contexts: [] });
  });

  it("un rapport suit la demande qui a confié la tâche, pas celle qui l’a suivie (AP-134)", async () => {
    const typed = { text: "", attachments: [], contexts: [] };
    mocks.agents.loaded.coord.archived = false;
    mocks.agents.loaded.coord.turns = [
      { ...turn("done"), id: "voix", startedAt: 10, user: { ...typed, spoken: true } },
      { ...turn("done"), id: "ecrit", startedAt: 30, user: typed },
    ];
    for (const [since, spoken] of [
      [20, true],
      [40, undefined],
    ] as const) {
      mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: true, turns: [turn("cancelled")] };
      await resume({}, { coordinator: "coord", message: "Rapport", since });
      expect(mocks.agents.send.mock.calls.at(-1)?.[1]).toHaveProperty("text", "Rapport");
      expect((mocks.agents.send.mock.calls.at(-1)?.[1] as { spoken?: boolean } | undefined)?.spoken).toBe(spoken);
    }
  });
});

/** Commandes rendues par `claim` à chaque appel, et les rapports rendus à Rust. */
const claims = (batches: Record<string, unknown>[][], ignored = false) => {
  const reports: Record<string, unknown>[] = [];
  mocks.invoke.mockImplementation(async (command: string, args: Record<string, unknown>) => {
    if (command === "agents.tasks.claim") return batches.shift() ?? [];
    if (command === "agents.tasks.report") {
      reports.push(args);
      return ignored ? { coordinator: "coord", ignored: true } : { coordinator: "coord", message: "Rapport" };
    }
    return null;
  });
  return reports;
};

describe("la coordinatrice pilote ses délégués", () => {
  it("relance le délégué dans sa conversation, avec sa consigne", async () => {
    mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: false, turns: [turn("done")] };
    const reports = claims([[{ ...claimed({}), conversation: "d1", launch: "continue", message: "Ajoute les tests" }]]);
    await runReadyTasks();
    expect(mocks.agents.create).not.toHaveBeenCalled();
    expect(mocks.agents.send).toHaveBeenCalledWith("d1", {
      text: `Précision de la coordinatrice : Ajoute les tests\n\n${RETURN_CONTRACT}`,
      attachments: [],
      contexts: [],
    });
    expect(reports).toHaveLength(1);
  });

  it("relance avec une question reportée sans lui remettre l’en-tête d’une précision", async () => {
    mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: false, turns: [turn("done")] };
    const message = "Question de la coordinatrice : Quelle version ?";
    claims([[{ ...claimed({}), conversation: "d1", launch: "continue", message }]]);
    await runReadyTasks();
    expect(mocks.agents.send).toHaveBeenCalledWith(
      "d1",
      expect.objectContaining({ text: `${message}\n\n${RETURN_CONTRACT}` }),
    );
  });

  it("relance sans consigne avec le message de relance", async () => {
    mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: false, turns: [turn("done")] };
    claims([[{ ...claimed({}), conversation: "d1", launch: "continue" }]]);
    await runReadyTasks();
    expect(mocks.agents.send).toHaveBeenCalledWith(
      "d1",
      expect.objectContaining({ text: `${RELAUNCH_MESSAGE}\n\n${RETURN_CONTRACT}` }),
    );
  });

  it("complète la tâche d’un délégué en cours : un seul rapport, à la fin de la précision", async () => {
    const waiters: ((turn: Record<string, unknown>) => void)[] = [];
    mocks.waitForTurn.mockImplementation(() => new Promise((resolve) => waiters.push(resolve)));
    const task = claimed({});
    const conversation = "delegue-documents · délégué";
    const reports = claims([
      [task],
      [
        {
          id: task.id,
          coordinator: "coord",
          conversation,
          launch: "message",
          message: "Précision de la coordinatrice : v2",
        },
      ],
    ]);
    const first = runReadyTasks();
    await vi.waitFor(() => expect(waiters).toHaveLength(1));
    await runReadyTasks();
    expect(mocks.invoke).toHaveBeenCalledWith("agents.tasks.claim", expect.objectContaining({ listening: [task.id] }));
    expect(mocks.agents.send).toHaveBeenLastCalledWith(
      conversation,
      { text: `Précision de la coordinatrice : v2\n\n${RETURN_CONTRACT}`, attachments: [], contexts: [] },
      expect.objectContaining({ now: true, keepReply: true, messageId: expect.stringMatching(/^task-extra:/) }),
    );
    // Le premier tour finit ; la précision part à sa suite : le rapport attend la fin de ce second tour.
    const done = 'Fait.\n```json\n{ "status": "success", "summary": "Base prête en v2" }\n```';
    mocks.agents.loaded[conversation] = {
      id: conversation,
      provider: "claude",
      archived: false,
      turns: [turn("done"), { ...turn("running"), id: "t2" }],
    };
    waiters[0]?.(turn("done", "Base prête"));
    await vi.waitFor(() => expect(waiters).toHaveLength(2));
    expect(reports).toHaveLength(0);
    waiters[1]?.({ ...turn("done", done), id: "t2" });
    await first;
    expect(reports).toHaveLength(1);
    expect(reports[0]).toMatchObject({ contract: { status: "success", summary: "Base prête en v2" } });
  });

  it("rend à Rust une précision arrivée quand personne n’attend plus le tour du délégué", async () => {
    claims([[{ id: "t9", coordinator: "coord", conversation: "d1", launch: "message", message: "Précision : v2" }]]);
    await runReadyTasks();
    expect(mocks.agents.send).not.toHaveBeenCalled();
    expect(mocks.invoke).toHaveBeenCalledWith("agents.tasks.defer", { id: "t9", text: "Précision : v2" });
  });

  it("arrête un délégué sans relancer la coordinatrice", async () => {
    mocks.agents.loaded.coord.archived = false;
    mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: false, turns: [turn("running")] };
    claims([[{ id: "t1", coordinator: "coord", conversation: "d1", launch: "stop" }]]);
    await runReadyTasks();
    expect(mocks.agents.cancel).toHaveBeenCalledWith("d1");
    // Son tour annulé rend son contrat : Rust l’ignore, et la coordinatrice ne reçoit rien.
    mocks.waitForTurn.mockImplementation(async () => ({ status: "cancelled", items: [], error: "Arrêté" }));
    const reports = claims([[claimed({})]], true);
    await runReadyTasks();
    expect(reports[0]).toMatchObject({ contract: { status: "cancelled" } });
    expect(mocks.agents.send).not.toHaveBeenCalledWith("coord", expect.anything(), expect.anything());
  });

  it("archive la conversation d’un délégué", async () => {
    mocks.agents.loaded.d1 = { id: "d1", provider: "claude", archived: false, turns: [turn("done")] };
    claims([[{ id: "t1", coordinator: "coord", conversation: "d1", launch: "archive" }]]);
    await runReadyTasks();
    expect(mocks.agents.archive).toHaveBeenCalledWith("d1");
  });
});

describe("arrêt des délégués d’une coordinatrice", () => {
  it("arrête chaque délégué que Rust rend encore au travail", async () => {
    mocks.invoke.mockImplementation(async (command: string) =>
      command === "agents.tasks.stop" ? { running: ["d1", "d2"], turns: [], tasks: ["t1", "t2"] } : null,
    );
    await stopDelegates("coord");
    expect(mocks.agents.cancel.mock.calls).toEqual([["d1"], ["d2"]]);
  });

  it("dit qu’un arrêt refusé laisse les délégués au travail, au lieu de le taire", async () => {
    useNotifications.setState({ items: [], toasts: [] });
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "agents.tasks.stop") throw new Error("Base indisponible");
      return null;
    });
    await stopDelegates("coord");
    expect(mocks.agents.cancel).not.toHaveBeenCalled();
    expect(useNotifications.getState().items).toContainEqual(
      expect.objectContaining({ title: "Délégués non arrêtés", description: "Base indisponible", tone: "error" }),
    );
  });
});

describe("« Arrêter » Alfred arrête tout ce qu’il a confié (AP-80)", () => {
  it("la mission en cours dans le fil d’un agent s’arrête, ce que l’utilisateur y attend reste", async () => {
    mailsThread([{ ...turn("running"), id: "mission-s1:1" }]);
    mocks.agents.runtime = {
      "fil-mails": { status: "responding", queued: [{ id: "à moi" }, { id: "task:s2:1" }] },
      coord: { status: "idle", queued: [{ id: "task:s1:1" }, { id: "ma question" }] },
    };
    mocks.invoke.mockImplementation(async (command: string) =>
      command === "agents.tasks.stop"
        ? {
            running: ["worker"],
            turns: [
              { conversation: "coord", turn: "task:s1:" },
              { conversation: "fil-mails", turn: "mission-s1:" },
              { conversation: "fil-mails", turn: "task:s2:" },
            ],
            tasks: ["s1", "s2"],
          }
        : null,
    );
    await stopEntrusted("coord");
    expect(mocks.agents.cancel.mock.calls.flat().sort()).toEqual(["fil-mails", "worker"]);
    expect(mocks.agents.unqueue.mock.calls).toEqual([
      ["coord", "task:s1:1"],
      ["fil-mails", "task:s2:1"],
    ]);
  });

  it("un tour de l’utilisateur dans le fil de l’agent n’est pas coupé", async () => {
    mailsThread([
      { ...turn("done"), id: "mission-s3:1" },
      { ...turn("running"), id: "à moi" },
    ]);
    mocks.invoke.mockResolvedValue({
      running: [],
      turns: [{ conversation: "fil-mails", turn: "mission-s3:" }],
      tasks: ["s3"],
    });
    await stopEntrusted("coord");
    expect(mocks.agents.cancel).not.toHaveBeenCalled();
  });

  it("un compte rendu déjà en route quand l’arrêt arrive ne relance pas Alfred", async () => {
    mocks.agents.loaded.coord = { ...mocks.agents.loaded.coord, archived: false, turns: [] };
    let rendre: (value: unknown) => void = () => undefined;
    let claims = [{ ...claimed({}), id: "s4" }];
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "agents.tasks.claim") return claims.splice(0);
      if (command === "agents.tasks.report") return new Promise((resolve) => (rendre = resolve));
      return command === "agents.tasks.stop" ? { running: [], turns: [], tasks: ["s4"] } : null;
    });
    const done = runReadyTasks();
    await settle();
    await stopEntrusted("coord");
    rendre({ coordinator: "coord", message: "Rapport" });
    await done;
    expect(mocks.agents.send).not.toHaveBeenCalledWith("coord", expect.anything(), expect.anything());
    // Relancée ensuite, la tâche rend compte comme avant.
    claims = [{ ...claimed({}), id: "s4" }];
    const again = runReadyTasks();
    await settle();
    rendre({ coordinator: "coord", message: "Rapport" });
    await again;
    expect(mocks.agents.send).toHaveBeenCalledWith("coord", expect.anything(), expect.anything());
  });

  it("un délégué qui refuse de s’arrêter se dit, les autres s’arrêtent quand même", async () => {
    mocks.invoke.mockResolvedValue({ running: ["d1", "d2"], turns: [], tasks: [] });
    mocks.agents.cancel.mockRejectedValueOnce(new Error("Refusé"));
    await expect(stopEntrusted("coord")).rejects.toThrow("Refusé");
    expect(mocks.agents.cancel).toHaveBeenCalledTimes(2);
  });
});

/** Fil de l’agent Mails, tel que le magasin le tient : ce qui y est déposé attend, puis devient un tour. */
function mailsThread(turns: Record<string, unknown>[] = []) {
  const thread = { id: "fil-mails", provider: "codex", archived: false, turns } as (typeof mocks.agents.loaded)[string];
  mocks.agents.loaded["fil-mails"] = thread;
  const waiters: ((value: Record<string, unknown>) => void)[] = [];
  mocks.waitForTurn.mockImplementation(() => new Promise((resolve) => waiters.push(resolve)));
  return {
    thread,
    /** Le tour `id` finit : ceux qui attendent la fin d’un tour l’apprennent. */
    end: async (id: string, content: string, status = "done") => {
      const ended = { ...turn(status, content), id };
      thread.turns = [...(thread.turns ?? []).filter((known) => known.id !== id), ended];
      mocks.agents.runtime = {};
      for (const resolve of waiters.splice(0)) resolve(ended);
      await new Promise((resolve) => setTimeout(resolve, 0));
    },
  };
}

const report = (contract: Record<string, unknown>) =>
  `Voici vos mails.\n\n\`\`\`alfred-report\n${JSON.stringify(contract)}\n\`\`\``;

const mission = { agent: "mails", agentName: "Mails", thread: true, rules: "Règles de la mission", key: "mails" };

/** Lance les tâches réclamées et rend les appels faits à Rust, sans attendre leur fin. */
function run(task: Record<string, unknown>) {
  const calls: [string, Record<string, unknown>][] = [];
  let claims = [{ ...claimed({ provider: "claude" }), ...mission, ...task }];
  mocks.invoke.mockImplementation(async (command: string, args: Record<string, unknown>) => {
    calls.push([command, args]);
    if (command === "agents.tasks.claim") return claims.splice(0);
    if (command === "agents.tasks.report") return { coordinator: "coord", message: "Rapport" };
    return null;
  });
  return {
    calls,
    reports: () => calls.filter(([command]) => command === "agents.tasks.report").map(([, args]) => args),
    done: runReadyTasks(),
    again: (action: Record<string, unknown>) => {
      claims = [{ ...claimed({}), ...mission, ...task, ...action }];
      return runReadyTasks();
    },
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("mission dans le fil unique de l’agent (AP-46)", () => {
  it("arrive comme un message du fil, sans autre conversation, et rend compte à la fin de son propre tour", async () => {
    const fil = mailsThread();
    const { calls, reports, done } = run({ id: "m1", goal: "Lis les 10 derniers mails." });
    await settle();
    expect(mocks.agents.create).not.toHaveBeenCalled();
    expect(calls).toContainEqual([
      "agents.tasks.attach",
      { id: "m1", conversation: "fil-mails", thread: true, provider: "codex", model: null },
    ]);
    const [id, message, options] = mocks.agents.send.mock.calls[0] as [
      string,
      Record<string, unknown>,
      { messageId: string },
    ];
    expect(id).toBe("fil-mails");
    expect(message).toMatchObject({
      text: "Lis les 10 derniers mails.",
      mission: { task: "m1", coordinator: "coord", from: "Alfred", to: "Mails" },
      contexts: [{ hidden: true, text: expect.stringContaining("Règles de la mission") }],
    });
    // Un tour de l’utilisateur finit d’abord : la mission attend encore dans la file.
    mocks.agents.runtime = { "fil-mails": { queued: [{ id: options.messageId }] } };
    fil.thread.turns = [{ ...turn("done"), id: "à moi" }];
    await settle();
    expect(reports()).toEqual([]);
    await fil.end(options.messageId, report({ status: "success", summary: "10 mails lus." }));
    await done;
    expect(reports()).toEqual([
      { id: "m1", contract: { status: "success", summary: "10 mails lus." }, text: "Voici vos mails." },
    ]);
  });

  it("sans bloc lisible, la réponse elle-même revient ; une question revient comme telle", async () => {
    for (const [content, contract] of [
      ["Trois mails importants.", { status: "partial", summary: "Trois mails importants." }],
      [
        'Lequel ?\n```alfred-question\n{"question":"Quel compte ?"}\n```',
        { status: "needs_information", questions: ["Quel compte ?"] },
      ],
    ] as const) {
      mocks.agents.send.mockClear();
      const fil = mailsThread();
      const { reports, done } = run({ id: crypto.randomUUID() });
      await settle();
      const [, , options] = mocks.agents.send.mock.calls[0] as [string, unknown, { messageId: string }];
      await fil.end(options.messageId, content);
      await done;
      expect(reports()[0]?.contract).toMatchObject(contract);
    }
  });

  it("arrêtée par Alfred pendant un autre travail, elle quitte la file sans couper ce travail", async () => {
    mailsThread([{ ...turn("running"), id: "à moi" }]);
    const { reports, done, again } = run({ id: "m2" });
    await settle();
    const [, , options] = mocks.agents.send.mock.calls[0] as [string, unknown, { messageId: string }];
    mocks.agents.runtime = { "fil-mails": { queued: [{ id: options.messageId }] } };
    await again({ launch: "stop", conversation: "fil-mails" });
    await done;
    expect(mocks.agents.unqueue).toHaveBeenCalledWith("fil-mails", options.messageId);
    expect(mocks.agents.cancel).not.toHaveBeenCalled();
    expect(mocks.agents.archive).not.toHaveBeenCalled();
    expect(reports()).toEqual([]);
  });

  it("fil déjà au travail : la mission part chez un sous-agent de même fiche, au lieu d’attendre (AP-49)", async () => {
    mailsThread([{ ...turn("running"), id: "à moi" }]);
    mocks.agents.headers = [{ id: "fil-mails", agent: "mails", thread: true, archived: false, started: true }];
    mocks.agents.runtime = { "fil-mails": { status: "responding", queued: [] } };
    mocks.waitForTurn.mockImplementation(async () => turn("done", "Fait."));
    await run({ id: "m4", goal: "Retrouve le contrat de Martin." }).done;
    expect(mocks.agents.create).toHaveBeenCalledTimes(1);
    const [id, message] = mocks.agents.send.mock.calls[0] as [string, { text: string }];
    expect(id).not.toBe("fil-mails");
    expect(message.text).toContain("Retrouve le contrat de Martin.");
    expect(message.text).toContain("Règles de la mission");
    expect(message.text).toContain(RETURN_CONTRACT);
  });

  it("deux missions reçues ensemble : la première prend le fil, la seconde un sous-agent (AP-49)", async () => {
    const fil = mailsThread();
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "agents.tasks.claim")
        return [
          { ...claimed({}), ...mission, id: "m5", goal: "Un" },
          { ...claimed({}), ...mission, id: "m6", goal: "Deux" },
        ];
      return command === "agents.tasks.report" ? { coordinator: "coord", message: "Rapport" } : null;
    });
    const done = runReadyTasks();
    await settle();
    expect(mocks.agents.create).toHaveBeenCalledTimes(1);
    const targets = mocks.agents.send.mock.calls.map(([id]) => id);
    expect(targets.filter((id) => id === "fil-mails")).toHaveLength(1);
    expect(targets).toHaveLength(2);
    const [, , options] = mocks.agents.send.mock.calls.find(([id]) => id === "fil-mails") as [
      string,
      unknown,
      { messageId: string },
    ];
    await fil.end(options.messageId, "Fait.");
    await done;
  });

  it("finie pendant un rechargement, son compte rendu part sans la relancer", async () => {
    const contract = { status: "success", summary: "Lu." };
    mailsThread([
      { ...turn("done", report(contract)), id: "mission-m3:1" },
      { ...turn("done", "Autre"), id: "à moi" },
    ]);
    const { reports, done } = run({ id: "m3", launch: "resume", conversation: "fil-mails" });
    await done;
    expect(mocks.agents.send.mock.calls.filter(([id]) => id === "fil-mails")).toEqual([]);
    expect(reports()[0]?.contract).toEqual(contract);
  });
});

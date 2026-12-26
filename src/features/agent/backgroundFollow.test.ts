import { beforeEach, describe, expect, it, type Mock, vi } from "vitest";
import type { AppInfo, Snapshot } from "../../lib/types";
import { useShell } from "../../shell/store";
import { createSession, type HarnessEvent, type HarnessSession, type SessionOptions } from "./harness";
import { requestTurn, type UserMessage, WORKER_TURN } from "./model";
import {
  flushAgentUpdates,
  releaseIdleAgentSessions,
  resetAgentEngine,
  tidyAgentThreads,
  useAgents,
  waitForTurn,
} from "./store";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn(), onNativeEvent: vi.fn() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: native.onNativeEvent,
}));
vi.mock("./systemNotification", () => ({ notifySystem: vi.fn(async () => true) }));
vi.mock("./harness", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./harness")>()),
  createSession: vi.fn(),
}));

interface FakeSession {
  options: SessionOptions;
  session: Record<"send" | "steer" | "answer" | "stopTask" | "cancel" | "close", Mock>;
  emit: (event: HarnessEvent) => void;
}

let sessions: FakeSession[];
let commands: Array<[string, Record<string, unknown> | undefined]>;
let coordinatorId = "";

beforeEach(() => {
  sessions = [];
  commands = [];
  native.onNativeEvent.mockReturnValue(() => undefined);
  native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    commands.push([command, args]);
    if (command === "agents.tasks.followUp") return { coordinator: coordinatorId, message: "Suite." };
    return null;
  });
  vi.mocked(createSession).mockImplementation(async (options) => {
    const fake: FakeSession = {
      options,
      emit: (event) => options.onEvent(event),
      session: {
        send: vi.fn(async () => undefined),
        steer: vi.fn(async () => undefined),
        answer: vi.fn(async () => undefined),
        stopTask: vi.fn(async () => undefined),
        cancel: vi.fn(async () => false),
        close: vi.fn(async () => options.onEvent({ type: "status", status: "closed" })),
      },
    };
    sessions.push(fake);
    return fake.session as unknown as HarnessSession;
  });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    info: { serverPort: 4100 } as AppInfo,
    view: { kind: "agent" },
  });
  resetAgentEngine();
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: true, follow: {} });
});

const message = (text: string): UserMessage => ({ text, attachments: [], contexts: [] });
const turns = (id: string) => useAgents.getState().loaded[id]!.turns;
const lastTurn = (id: string) => turns(id).at(-1)!;
const called = (command: string) => commands.filter(([name]) => name === command).map(([, args]) => args);

function start() {
  const created = useAgents.getState().create({ provider: "claude", model: "opus", autonomy: "auto" });
  useAgents.setState({ activeId: created.id });
  return created.id;
}

/** Un tour complet : l’agent pose un suivi et finit. */
async function follows(id: string, extra: Partial<UserMessage> = {}) {
  await useAgents.getState().send(id, { ...message("Suis le travail"), ...extra });
  const live = sessions.at(-1)!;
  const ended = waitForTurn(id);
  live.emit({ type: "status", status: "responding" });
  live.emit(task("running"));
  live.emit({ type: "message", itemId: "m1", content: "Je suis le travail.", replace: true });
  live.emit({ type: "status", status: "idle" });
  await ended;
  return live;
}

const task = (status: "running" | "completed" | "failed" | "stopped", background = true) =>
  ({
    type: "task",
    taskId: "b1",
    kind: "command",
    title: "Attendre le travail",
    background,
    status,
    startedAt: Date.now(),
    ...(status === "running" ? {} : { endedAt: Date.now() }),
  }) as HarnessEvent;

/** Le temps du repos dépassé. */
const rested = () => releaseIdleAgentSessions(10 * 60_000, Date.now() + 20 * 60_000);

const answers = (live: FakeSession, content: string) => {
  live.emit({ type: "message", itemId: `fin-${content}`, content, replace: true });
  flushAgentUpdates();
};

describe("AP-151 · A : une commande de fond retient la session", () => {
  it("en cours, elle garde la session ; finie, la session se libère", async () => {
    const id = start();
    const live = await follows(id);
    expect(await rested()).toBe(0);
    live.emit(task("completed"));
    expect(await rested()).toBe(1);
  });

  it("au premier plan, elle ne change rien", async () => {
    const id = start();
    const live = await follows(id);
    live.emit(task("completed"));
    live.emit({ ...task("running", false), taskId: "p1" } as HarnessEvent);
    expect(await rested()).toBe(1);
  });

  it("retient aussi le rangement du fil", async () => {
    const id = start();
    useAgents.getState().update(id, { thread: true });
    useAgents.setState({ ready: true });
    await follows(id);
    await tidyAgentThreads();
    expect(called("conversations.tidy")).toEqual([{ busy: [id] }]);
  });
});

describe("AP-151 · B : la fin d’une commande de fond a son tour", () => {
  it.each(["completed", "failed", "stopped"] as const)("finie (%s), la réponse du harnais a son tour", async (end) => {
    const id = start();
    const live = await follows(id);
    live.emit(task(end));
    answers(live, "Le travail est fini.");
    expect(turns(id)).toHaveLength(2);
    expect(lastTurn(id).id.startsWith(WORKER_TURN)).toBe(true);
    expect(lastTurn(id).user.text).toContain("Attendre le travail");
    expect(lastTurn(id).items).toMatchObject([{ kind: "message", content: "Le travail est fini." }]);
    expect(requestTurn(turns(id))?.user.text).toBe("Suis le travail");
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
  });

  it("demandée à la voix, la suite se dit", async () => {
    const id = start();
    const live = await follows(id, { spoken: true });
    live.emit(task("completed"));
    answers(live, "C’est fini.");
    expect(lastTurn(id).user.spoken).toBe(true);
  });

  it("finie pendant une réponse, pas de second tour", async () => {
    const id = start();
    const live = await follows(id);
    await useAgents.getState().send(id, message("Autre chose"));
    live.emit(task("completed"));
    answers(live, "Voilà, et le travail est fini.");
    expect(turns(id)).toHaveLength(2);
  });

  it("arrêtée par l’utilisateur, elle ne réveille pas", async () => {
    const id = start();
    const live = await follows(id);
    await useAgents.getState().stopTask(id, "b1");
    live.emit(task("stopped"));
    answers(live, "Un reste.");
    expect(turns(id)).toHaveLength(1);
  });

  it("la fin tardive d’un élément déjà montré n’ouvre pas de tour à elle seule (Codex)", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Suis le travail"));
    const live = sessions.at(-1)!;
    const command = { type: "activity", itemId: "c1", kind: "command", title: "Commande" } as const;
    live.emit({ ...command, status: "running" });
    live.emit(task("running"));
    live.emit({ type: "message", itemId: "m1", content: "Je suis le travail.", replace: true });
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    live.emit(task("completed"));
    live.emit({ type: "activityDelta", itemId: "c1", content: "FINI" });
    live.emit({ ...command, status: "completed" });
    flushAgentUpdates();
    expect(turns(id)).toHaveLength(1);
    live.emit({ type: "status", status: "responding" });
    answers(live, "Le travail est fini.");
    expect(turns(id)).toHaveLength(2);
  });

  it("au premier plan, elle n’ouvre rien", async () => {
    const id = start();
    const live = await follows(id);
    live.emit(task("completed"));
    await useAgents.getState().send(id, message("Deux"));
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    live.emit({ ...task("completed", false), taskId: "p1" } as HarnessEvent);
    useAgents.setState((state) => ({ runtime: { ...state.runtime, [id]: { ...state.runtime[id]!, tasks: {} } } }));
    live.emit({ ...task("completed", false), taskId: "p1" } as HarnessEvent);
    answers(live, "Un reste.");
    expect(turns(id)).toHaveLength(2);
  });

  it("venue d’une mission, la suite revient à Alfred et la pastille ne la redit pas", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(false);
    const coordinator = start();
    coordinatorId = coordinator;
    const id = start();
    const live = await follows(id, {
      mission: { task: "t1", coordinator, from: "Alfred", to: "T3 Code" },
    });
    commands.length = 0;
    live.emit(task("completed"));
    answers(live, "Le compte rendu.");
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(called("agents.tasks.followUp")).toHaveLength(1));
    expect(called("agents.tasks.followUp")[0]).toMatchObject({ id: "t1", text: "Le compte rendu." });
    await vi.waitFor(() => expect(turns(coordinator)).toHaveLength(1));
    expect(called("pill.report")).toEqual([]);
    vi.restoreAllMocks();
  });
});

describe("AP-151 · C : ce que la fermeture d’une session dit au cœur", () => {
  it("« Arrêter » : la commande ne relance rien", async () => {
    const id = start();
    const live = await follows(id);
    await useAgents.getState().cancel(id);
    await vi.waitFor(() => expect(live.session.close).toHaveBeenCalled());
    expect(live.session.cancel).toHaveBeenCalledWith("drop");
    expect(live.session.close).toHaveBeenCalledWith("drop");
  });

  it("archivée : rien ne relance", async () => {
    const id = start();
    const live = await follows(id);
    await useAgents.getState().archive(id);
    expect(live.session.close).toHaveBeenCalledWith("drop");
  });

  it("changement d’espace : la relance attend la réouverture", async () => {
    const id = start();
    const live = await follows(id);
    await useAgents.getState().cancel(id, { tasks: "later" });
    await vi.waitFor(() => expect(live.session.close).toHaveBeenCalledWith("later"));
  });

  it("erreur du harnais : le suivi est perdu, l’agent sera relancé", async () => {
    const id = start();
    const live = await follows(id);
    live.emit({ type: "error", message: "panne" });
    await vi.waitFor(() => expect(live.session.close).toHaveBeenCalled());
    expect(live.session.close).toHaveBeenCalledWith("lost");
  });
});

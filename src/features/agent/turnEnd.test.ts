import { beforeEach, describe, expect, it, vi } from "vitest";
import { useShell } from "../../shell/store";
import { createSession, type HarnessSession, type SessionOptions } from "./harness";
import { flushAgentUpdates, resetAgentEngine, useAgents, waitForTurn } from "./store";

const native = vi.hoisted(() => ({ invoke: vi.fn(), onNativeEvent: vi.fn(() => () => undefined) }));
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  ...native,
}));
vi.mock("./harness", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./harness")>()),
  createSession: vi.fn(),
}));
/** Aucune annonce branchée : le magasin ne garde que ce qu’il leur rend. */
const announcements = vi.hoisted(() => ({
  isViewed: vi.fn(() => false),
  announce: vi.fn(),
  announceSystem: vi.fn(),
  ended: vi.fn(),
  late: vi.fn(),
}));
vi.mock("./turnAnnouncements", () => ({ createTurnAnnouncements: () => announcements }));

let sessions: SessionOptions[];
const sent = vi.fn(async () => undefined);

beforeEach(() => {
  sessions = [];
  vi.clearAllMocks();
  native.invoke.mockResolvedValue(null);
  vi.mocked(createSession).mockImplementation(async (options) => {
    sessions.push(options);
    return { send: sent, close: async () => undefined } as unknown as HarnessSession;
  });
  useShell.setState({ view: { kind: "agent" } });
  resetAgentEngine();
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: true, loadError: undefined });
});

describe("fin d’un tour sans annonce branchée", () => {
  it("finit le tour, l’enregistre et fait partir le message suivant, en rendant une fin par tour", async () => {
    const { id } = useAgents.getState().create({ provider: "codex", model: "gpt-5", autonomy: "ask" });
    const message = (text: string) => ({ text, attachments: [], contexts: [] });
    const turns = () => useAgents.getState().loaded[id]!.turns;
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    const answer = (content: string) => {
      const live = sessions.at(-1)!;
      live.onEvent({ type: "status", status: "responding" });
      live.onEvent({ type: "message", itemId: content, content, replace: true });
      live.onEvent({ type: "status", status: "idle" });
      flushAgentUpdates();
    };
    const first = waitForTurn(id);
    answer("Fait.");
    await expect(first).resolves.toMatchObject({ status: "done" });
    await vi.waitFor(() => expect(turns()).toHaveLength(2));
    await vi.waitFor(() => expect(sent).toHaveBeenCalledTimes(2));
    const second = waitForTurn(id);
    answer("Lequel ?");
    await expect(second).resolves.toMatchObject({ status: "done" });

    expect(turns().map((turn) => turn.status)).toEqual(["done", "done"]);
    expect(useAgents.getState().loaded[id]!.unread).toBe(true);
    expect(useAgents.getState().runtime[id]).toMatchObject({ status: "idle", queued: [] });
    expect(native.invoke.mock.calls.some(([command]) => command === "conversations.save")).toBe(true);
    expect(announcements.ended.mock.calls.map(([end]) => [end.turn.id, end.last, end.viewed])).toEqual([
      [turns()[0]!.id, false, false],
      [turns()[1]!.id, true, false],
    ]);
    expect(announcements.late).not.toHaveBeenCalled();
  });
});

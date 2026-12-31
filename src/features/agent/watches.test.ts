import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.mock("../../shell/coreLag", () => ({ onCoreCatchUp: vi.fn(() => () => {}) }));
const send = vi.fn<(conversation: string, message: { text: string }) => Promise<void>>();
const agents = {
  getState: () => ({ ensureLoaded: async () => {}, loaded: { c1: { id: "c1" } }, send }),
} as unknown as AgentStore;

import { invoke, onNativeEvent } from "../../lib/native";
import type { AgentStore } from "./storeTypes";
import { bindAgentWatches } from "./watches";

const watch = (id: string) => ({ id, conversation: "c1", message: id, status: "fired" });

describe("suivis", () => {
  beforeEach(() => send.mockReset());

  it("un suivi déclenché pendant une relance part ensuite, une fois", async () => {
    const fired = ["A"];
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "agents.watches.pending") return fired.map(watch) as never;
      if (command === "agents.watches.delivered") fired.splice(fired.indexOf((args as { id: string }).id), 1);
      return null as never;
    });
    let release = () => {};
    send.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    );
    bindAgentWatches(agents);
    await vi.waitFor(() => expect(send).toHaveBeenCalledTimes(1));
    const signal = vi.mocked(onNativeEvent).mock.calls.find(([event]) => event === "agent:watches")?.[1];
    fired.push("B");
    signal?.({ fired: true });
    release();
    await vi.waitFor(() => expect(send).toHaveBeenCalledTimes(2));
    expect(send.mock.calls.map(([, message]) => message.text)).toEqual(["A", "B"]);
  });
});

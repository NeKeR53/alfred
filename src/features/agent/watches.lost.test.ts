import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.mock("../../shell/coreLag", () => ({ onCoreCatchUp: vi.fn(() => () => {}) }));
const send = vi.fn<(conversation: string, message: { text: string; spoken?: boolean }) => Promise<void>>();
const state = {
  ensureLoaded: async () => {},
  loaded: {
    c1: { id: "c1", turns: [{ id: "u", user: { text: "Suis", contexts: [], spoken: true }, startedAt: 1 }] },
  },
  headers: [{ id: "c1" }, { id: "illisible" }],
  send,
};
const agents = { getState: () => state } as unknown as AgentStore;
const notify = vi.hoisted(() => vi.fn());
vi.mock("../../shell/notifications", () => ({ notify }));

import { invoke } from "../../lib/native";
import type { AgentStore } from "./storeTypes";
import { bindAgentWatches } from "./watches";

const lost = (id: string, conversation = "c1") => ({
  id,
  conversation,
  status: "fired",
  reason: "lost",
  commands: [
    { title: "Attendre le travail", command: "sleep 9", cause: "restarted" },
    { title: "npm run dev", command: "npm run dev", cause: "closed" },
  ],
});

beforeEach(() => {
  send.mockReset();
  notify.mockReset();
});

it("un suivi perdu part en un message : commandes, causes et consigne (AP-151)", async () => {
  const delivered: string[] = [];
  let cancelled = false;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "agents.watches.pending") return [lost("lost-0", "illisible"), lost("lost-1")] as never;
    if (command === "agents.watches.delivered") delivered.push((args as { id: string }).id);
    if (command === "agents.watches.cancelConversation") cancelled = true;
    return null as never;
  });
  bindAgentWatches(agents);
  await vi.waitFor(() => expect(delivered).toEqual(["lost-1"]));
  expect(send).toHaveBeenCalledTimes(1);
  const [, message, options] = send.mock.calls[0] as unknown as [string, { text: string; spoken?: boolean }, object];
  expect(options).toEqual({ messageId: "watch:lost-1" });
  expect(message.spoken).toBe(true);
  expect(message.text).toContain("- Attendre le travail : `sleep 9` (Alfred a été fermé ou a changé d’espace)");
  expect(message.text).toContain("- npm run dev (sa session a été fermée)");
  expect(message.text).toContain("lis où en est le travail");
  // La conversation connue mais illisible garde son suivi.
  expect(cancelled).toBe(false);
});

it("une lecture ou un envoi en panne se dit, et le suivi reste à livrer (AP-151)", async () => {
  const delivered: string[] = [];
  send.mockRejectedValue(new Error("refus"));
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "agents.watches.pending") return [lost("lost-2")] as never;
    if (command === "agents.watches.delivered") delivered.push((args as { id: string }).id);
    return null as never;
  });
  bindAgentWatches(agents);
  await vi.waitFor(() => expect(notify).toHaveBeenCalledTimes(1));
  expect(delivered).toEqual([]);
  vi.mocked(invoke).mockRejectedValue(new Error("base illisible"));
  bindAgentWatches(agents);
  await vi.waitFor(() => expect(notify).toHaveBeenCalledTimes(2));
  expect(notify.mock.calls[1][0].description).toContain("base illisible");
});

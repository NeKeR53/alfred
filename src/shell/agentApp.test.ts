/**
 * `alfred app` (AP-172) côté fenêtre : « ouvrir » arrive au bon endroit (rubrique, page, conversation, fil d’un agent),
 * et une conversation changée par un agent l’est par le chemin du menu.
 */
import { beforeEach, expect, it, vi } from "vitest";
import { invoke } from "../lib/native";

const seen = vi.hoisted(() => ({ calls: [] as unknown[][], handlers: new Map<string, (payload: unknown) => void>() }));

vi.mock("../lib/native", async (original) => ({
  ...(await original<typeof import("../lib/native")>()),
  invoke: vi.fn(async (command: string) => (command === "ui.claim" ? true : null)),
  onNativeEvent: vi.fn((name: string, handler: (payload: unknown) => void) => {
    seen.handlers.set(name, handler);
    return () => {};
  }),
}));
vi.mock("../features/settings/open", () => ({ openSettings: (tab: string) => seen.calls.push(["settings", tab]) }));
vi.mock("../features/agent/threadActions", () => ({
  ensureThread: async () => "fil",
  openThread: async (agent: string) => void seen.calls.push(["agent", agent]),
}));
vi.mock("../features/automations/agentRuns", () => ({
  openConversation: async (id: string) => void seen.calls.push(["conversation", id]),
  letOwnerClaimFirst: async () => {},
  runsHere: () => false,
}));
vi.mock("./store", () => ({
  useShell: { getState: () => ({ openPage: (page: string) => seen.calls.push(["page", page]) }), setState: vi.fn() },
}));
vi.mock("../features/agent/store", () => ({
  waitForTurn: async () => null,
  useAgents: {
    getState: () => ({
      loaded: { devis: {} },
      headers: [],
      ensureLoaded: async () => {},
      rename: async (id: string, title: string) => void seen.calls.push(["rename", id, title]),
      archive: async (id: string) => void seen.calls.push(["archive", id]),
      remove: async (id: string) => void seen.calls.push(["remove", id]),
    }),
    subscribe: () => () => {},
  },
}));
vi.mock("../features/pill/work", () => ({ bindWork: () => {} }));

const { bindPillAgent } = await import("../features/pill/agentBridge");
const { bindAgentApp } = await import("./agentApp");
bindPillAgent();
bindAgentApp();

beforeEach(() => {
  seen.calls.length = 0;
  vi.mocked(invoke).mockClear();
});

const send = (name: string, payload: unknown) => seen.handlers.get(name)?.(payload);

it("ouvre l’endroit demandé", async () => {
  send("pill:open", { settings: "voix" });
  send("pill:open", { page: "notes/accueil" });
  send("pill:open", { conversation: "c1" });
  send("pill:open", { agent: "mails" });
  await vi.waitFor(() =>
    expect(seen.calls).toEqual([
      ["settings", "voix"],
      ["page", "notes/accueil"],
      ["conversation", "c1"],
      ["agent", "mails"],
    ]),
  );
});

it("renomme, range et supprime une conversation, puis répond au cœur", async () => {
  send("app:conversation", { requestId: "r1", action: "change", id: "devis", title: "Devis Lyon", archived: true });
  await vi.waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("ui.resolve", { requestId: "r1", result: { changed: "devis" } }),
  );
  send("app:conversation", { requestId: "r2", action: "delete", id: "devis" });
  await vi.waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("ui.resolve", expect.objectContaining({ requestId: "r2" })),
  );
  send("app:conversation", { requestId: "r3", action: "change", id: "absente", archived: false });
  await vi.waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("ui.resolve", { requestId: "r3", error: "Conversation introuvable : absente" }),
  );
  expect(seen.calls).toEqual([
    ["rename", "devis", "Devis Lyon"],
    ["archive", "devis"],
    ["remove", "devis"],
  ]);
});

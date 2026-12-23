/**
 * Nouvelles que la pastille dit (`pill:told`, AP-51) et notifications demandées par un agent (`agent:notify`) : une ligne
 * dans la cloche, et ni surimpression ni notification du système quand la pastille a déjà parlé.
 */
import { beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  handlers: new Map<string, (payload: unknown) => void>(),
  invoke: vi.fn(async (command: string, _args?: unknown): Promise<unknown> => {
    // Après un redémarrage : un mail annoncé, que personne n’a ouvert.
    if (command === "ui.waiting")
      return [{ title: "Mail d’hier", failed: false, source: "Mails", agent: "mails", content: "content:0" }];
    return command === "ui.claim" ? true : null;
  }),
  notifySystem: vi.fn(async () => true),
  openThread: vi.fn(async () => undefined),
  openConversation: vi.fn(async () => undefined),
  openPage: vi.fn(),
}));
vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  invoke: mocks.invoke,
  notifySystem: mocks.notifySystem,
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    mocks.handlers.set(name, handler);
    return () => undefined;
  },
}));
vi.mock("./threadActions", () => ({ openThread: mocks.openThread }));
vi.mock("../automations/agentRuns", () => ({ openConversation: mocks.openConversation }));

import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { bindAgentNotify } from "./agentNotify";

bindAgentNotify();
const bell = () => useNotifications.getState();
await vi.waitFor(() => expect(bell().items).toHaveLength(1));
const startLines = bell().items.map((item) => item.title);
const startAction = bell().items[0].action;
const emit = (name: string, payload: unknown) => mocks.handlers.get(name)!(payload);

beforeEach(() => {
  for (const mock of [mocks.notifySystem, mocks.openThread, mocks.openConversation]) mock.mockClear();
  bell().clear();
  useShell.setState({ openPage: mocks.openPage });
});

it("au démarrage, la cloche reprend les contenus non ouverts ; « Ouvrir » les montre en grand (AP-113)", () => {
  expect(startLines).toEqual(["Mail d’hier"]);
  startAction?.run();
  expect(mocks.invoke).toHaveBeenCalledWith("pill.open", { content: "content:0", conversation: "agent:mails" });
  expect(mocks.openThread).not.toHaveBeenCalled();
});

it("« Ouvrir » montre ce qu’un agent annonce, jamais son fil (AP-113)", async () => {
  emit("pill:told", { title: "Mail de Paul", failed: false, source: "Mails", agent: "mails", content: "content:1" });
  const ask = { title: "Devis", tone: "info", source: "Mails", conversation: "c1" };
  emit("agent:notify", { ...ask, requestId: "r3", content: "content:2" });
  emit("agent:notify", { ...ask, requestId: "r4", title: "Relevé fait" });
  await vi.waitFor(() => expect(bell().items).toHaveLength(3));
  for (const item of bell().items) item.action?.run();
  expect(mocks.invoke).toHaveBeenCalledWith("pill.open", { content: "content:1", conversation: "agent:mails" });
  expect(mocks.invoke).toHaveBeenCalledWith("pill.open", { content: "content:2", conversation: "c1" });
  expect(mocks.openThread).not.toHaveBeenCalled();
  expect(mocks.openConversation).not.toHaveBeenCalled();
});

it("ce que la pastille dit reste dans la cloche, et s’ouvre au même endroit", () => {
  emit("pill:told", { title: "La réunion est transcrite", failed: false, source: "Alfred", page: "reunions/liste" });
  emit("pill:told", { title: "3 mails", body: "Paul", failed: false, source: "Mails", agent: "mails" });
  emit("pill:told", { title: "Relevé impossible", failed: true, source: "Mails", conversation: "c1" });
  expect(bell().items.map((item) => [item.title, item.tone, item.source])).toEqual([
    ["Relevé impossible", "error", "Mails"],
    ["3 mails", "info", "Mails"],
    ["La réunion est transcrite", "info", "Alfred"],
  ]);
  expect(bell().toasts).toEqual([]);
  for (const item of bell().items) item.action?.run();
  expect(mocks.openPage).toHaveBeenCalledWith("reunions/liste");
  expect(mocks.openThread).toHaveBeenCalledWith("mails");
  expect(mocks.openConversation).toHaveBeenCalledWith("c1");
  expect(mocks.notifySystem).not.toHaveBeenCalled();
});

it("le fil est déjà sous ses yeux : la surimpression de l’app le montre, jamais le système (AP-116)", () => {
  emit("pill:told", {
    title: "3 mails",
    failed: false,
    source: "Mails",
    conversation: "c1",
    content: "content:3",
    toast: true,
  });
  expect(bell().toasts).toHaveLength(1);
  bell().items[0].action?.run();
  expect(mocks.invoke).toHaveBeenCalledWith("pill.open", { content: "content:3", conversation: "c1" });
  expect(mocks.notifySystem).not.toHaveBeenCalled();
});

it("la demande d’un agent se montre une fois ; déjà dite, elle ne passe pas par le système", async () => {
  const ask = { title: "Relevé fait", tone: "info", source: "Mails" };
  emit("agent:notify", { ...ask, requestId: "r1", told: true });
  emit("agent:notify", { ...ask, requestId: "r2" });
  emit("agent:notify", { ...ask, requestId: "r2" });
  await vi.waitFor(() =>
    expect(mocks.invoke).toHaveBeenCalledWith("ui.resolve", expect.objectContaining({ requestId: "r2" })),
  );
  expect([bell().items.length, bell().toasts.length, mocks.notifySystem.mock.calls.length]).toEqual([2, 1, 1]);
});

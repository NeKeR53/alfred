import { renderHook } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: vi.fn(() => () => undefined),
}));

import type { Conversation, ConversationHeader } from "./model";
import { hasEntrustedWork, useStopRunning } from "./stopRunning";
import { useAgents } from "./store";

const thread = { id: "fil", thread: true, turns: [] } as unknown as Conversation;
const run = {
  id: "auto-1",
  title: "Relevé",
  lastStatus: "running",
  origin: { reference: "automation:releve", title: "Relevé" },
} as unknown as ConversationHeader;
const passages = [{ id: "tri", name: "Tri", startedAt: 1 }];
const stop = vi.fn(async () => undefined);
const running = (work: ConversationHeader[], alone = passages) =>
  renderHook(() => useStopRunning(thread, work, alone)).result.current;

beforeEach(() => {
  native.invoke.mockReset();
  native.invoke.mockResolvedValue({ stopped: true });
  stop.mockClear();
  useAgents.setState({ headers: [], loaded: {}, runtime: {}, stop } as never);
});

it("seuls des passages tournent : « Arrêter » les arrête (AP-81)", async () => {
  await running([run])?.();
  expect(native.invoke.mock.calls).toEqual([
    ["automations.stop", { id: "releve", conversation: "auto-1" }],
    ["automations.stop", { id: "tri" }],
  ]);
  expect(stop).not.toHaveBeenCalled();
});

it("un worker tourne : il s’arrête, les automatisations continuent (AP-80)", async () => {
  useAgents.setState({ headers: [{ id: "w", parent: "fil", lastStatus: "running" }] } as never);
  await running([run])?.();
  expect(stop).toHaveBeenCalledWith("fil");
  expect(native.invoke).not.toHaveBeenCalled();
});

it("seul un sous-agent natif tourne encore : il s’arrête avec son fil (AP-87)", async () => {
  const tasks = (kind: string, status: string) => ({ runtime: { fil: { tasks: { t: { kind, status } } } } }) as never;
  useAgents.setState(tasks("agent", "running"));
  await running([], [])?.();
  expect(stop).toHaveBeenCalledWith("fil");
  useAgents.setState(tasks("agent", "completed"));
  expect(running([], [])).toBeUndefined();
  // Une commande de fond a son propre bouton.
  useAgents.setState(tasks("command", "running"));
  expect(running([], [])).toBeUndefined();
});

it("rien ne tourne, ou la conversation n’est pas un fil : pas d’arrêt offert", () => {
  expect(running([{ ...run, lastStatus: "done" }], [])).toBeUndefined();
  expect(renderHook(() => useStopRunning(undefined, [run], passages)).result.current).toBeUndefined();
});

it("une mission menée dans le fil d’un autre agent compte ; un tour de l’utilisateur, non", () => {
  const loaded = (mission?: { coordinator: string }) =>
    ({ mails: { turns: [{ status: "running", user: { mission } }] } }) as never;
  expect(hasEntrustedWork([], loaded({ coordinator: "fil" }), "fil")).toBe(true);
  expect(hasEntrustedWork([], loaded({ coordinator: "autre" }), "fil")).toBe(false);
  expect(hasEntrustedWork([], loaded(), "fil")).toBe(false);
});

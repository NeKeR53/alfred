/**
 * Pont de la pastille (`pill:agent`) : le message va dans la conversation « Pastille » de l’agent Alfred, recréée si
 * elle manque ; une réponse à une question ne va que dans la conversation qui l’a posée.
 */
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  invoke: vi.fn(),
  onNativeEvent: vi.fn(),
}));

const store = vi.hoisted(() => ({
  created: [] as Array<Record<string, unknown>>,
  sent: [] as Array<{ id: string; text: string; contexts: Array<{ id: string; title: string; text: string }> }>,
  loaded: {} as Record<string, { id: string; archived: boolean }>,
  headers: [] as Array<{ id: string }>,
  loadError: undefined as string | undefined,
  finish: undefined as ((turn: unknown) => void) | undefined,
  messageId: undefined as string | undefined,
}));

vi.mock("../agent/store", () => ({
  useAgents: {
    getState: () => ({
      loaded: store.loaded,
      headers: store.headers,
      loadError: store.loadError,
      runtime: {},
      ready: true,
      ensureLoaded: async () => undefined,
      create: (options: Record<string, unknown>) => {
        store.created.push(options);
        const id = (options.id as string | undefined) ?? "pastille-nouvelle";
        store.loaded[id] = { id, archived: false };
        return { id };
      },
      send: async (
        id: string,
        message: { text: string; contexts: Array<{ id: string; title: string; text: string }> },
        options?: { messageId?: string },
      ) => {
        store.sent.push({ id, text: message.text, contexts: message.contexts });
        store.messageId = options?.messageId;
        // Le tour se termine une fois le message parti.
        queueMicrotask(() => store.finish?.({ id: options?.messageId, status: "done", text: "C’est fait." }));
      },
    }),
  },
  waitForTurn: () =>
    new Promise((resolve) => {
      store.finish = resolve;
    }),
}));

vi.mock("../agent/model", () => ({ lastAssistantText: (turn: { text: string }) => turn.text }));

import { runPillRequest } from "./agentBridge";

beforeEach(() => {
  store.created.length = 0;
  store.sent.length = 0;
  for (const key of Object.keys(store.loaded)) delete store.loaded[key];
  store.finish = undefined;
  store.headers.length = 0;
  store.loadError = undefined;
});

const request = { requestId: "r1", text: "Ferme le ticket PROJ-12", contexts: [{ title: "Pastille", text: "Court." }] };

it("crée la conversation « Pastille » de l’agent Alfred, y envoie le message et rend la réponse", async () => {
  const answer = await runPillRequest({ ...request, conversation: "pastille-1", pastille: true });
  expect(store.created).toEqual([{ id: "pastille-1", title: "Pastille" }]);
  // Conversation d’Alfred : aucun autre agent n’est posé.
  expect(store.created[0]).not.toHaveProperty("agent");
  expect(store.sent).toEqual([
    {
      id: "pastille-1",
      text: "Ferme le ticket PROJ-12",
      contexts: [{ id: expect.any(String), title: "Pastille", text: "Court." }],
    },
  ]);
  expect(store.messageId).toBe("pill-r1");
  expect(answer).toEqual({ conversation: "pastille-1", status: "done", text: "C’est fait." });
});

it("garde une conversation « Pastille » qui existe, et en crée une autre si elle est archivée", async () => {
  store.loaded["pastille-1"] = { id: "pastille-1", archived: false };
  await runPillRequest({ ...request, conversation: "pastille-1", pastille: true });
  expect(store.created).toEqual([]);

  store.loaded["pastille-1"] = { id: "pastille-1", archived: true };
  const answer = await runPillRequest({ ...request, requestId: "r2", conversation: "pastille-1", pastille: true });
  expect(store.created).toEqual([{ title: "Pastille" }]);
  expect(answer.conversation).toBe("pastille-nouvelle");
});

it("une réponse à une question ne part pas ailleurs quand sa conversation a disparu", async () => {
  const answer = await runPillRequest({ ...request, conversation: "c-supprimee", pastille: false });
  expect(answer.status).toBe("gone");
  expect(answer.error).toMatch(/supprimée/);
  expect(store.created).toEqual([]);
  expect(store.sent).toEqual([]);
});

it("une conversation « Pastille » listée mais illisible n’est jamais remplacée par une neuve", async () => {
  store.headers.push({ id: "pastille-1" });
  store.loadError = "Conversation illisible";
  await expect(runPillRequest({ ...request, conversation: "pastille-1", pastille: true })).rejects.toThrow(
    "Conversation illisible",
  );
  expect(store.created).toEqual([]);
  expect(store.sent).toEqual([]);
});

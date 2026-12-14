import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { type AgentSpec, type PageConversation, useDocumentConversation } from "./index";
import { ALFRED_MESSAGE, type FrameRequest } from "./protocol";

const agent: AgentSpec = { instruction: "Aide à rédiger le document ouvert." };

/** Coquille simulée : les conversations de la page, chacune liée à son document. */
let conversations: Array<PageConversation & { spec?: AgentSpec }>;
let calls: Array<{ method: string; params: Record<string, unknown> }>;

function answer(id: string, result: unknown) {
  window.dispatchEvent(
    new MessageEvent("message", { source: window, data: { alfred: ALFRED_MESSAGE, kind: "response", id, result } }),
  );
}

beforeEach(() => {
  conversations = [];
  calls = [];
  vi.spyOn(window.parent, "postMessage").mockImplementation((message: unknown) => {
    const request = message as FrameRequest;
    if (request.kind !== "request") return;
    const params = (request.params ?? {}) as Record<string, unknown>;
    calls.push({ method: request.method, params });
    if (request.method === "agents.list") {
      const listed = conversations
        .filter((item) => params.document === undefined || item.document?.id === params.document)
        .sort((left, right) => right.updatedAt - left.updatedAt);
      queueMicrotask(() => answer(request.id, structuredClone(listed)));
    }
    if (request.method === "agents.create") {
      const document = params.document as { id: string; title?: string };
      const created = {
        id: `c${conversations.length + 1}`,
        state: "idle" as const,
        started: false,
        createdAt: 10 + conversations.length,
        updatedAt: 10 + conversations.length,
        document: { id: document.id, title: document.title ?? document.id },
      };
      conversations.push(created);
      queueMicrotask(() => answer(request.id, { id: created.id }));
    }
  });
});

afterEach(() => vi.restoreAllMocks());

const created = () => calls.filter((call) => call.method === "agents.create");

it("une conversation par document : changer de document change de conversation, y revenir rend la sienne", async () => {
  const { result, rerender } = renderHook(({ document }) => useDocumentConversation(document, agent), {
    initialProps: { document: { id: "notes/a.md", title: "Note A" } as { id: string; title: string } | undefined },
  });
  await waitFor(() => expect(result.current.conversation).toBe("c1"));
  expect(created()[0]?.params).toEqual({ spec: agent, document: { id: "notes/a.md", title: "Note A" } });
  // L’utilisateur a parlé dans la conversation de A.
  conversations[0] = { ...conversations[0], started: true, updatedAt: 50 } as (typeof conversations)[0];

  rerender({ document: { id: "notes/b.md", title: "Note B" } });
  expect(result.current.conversation).toBeUndefined();
  await waitFor(() => expect(result.current.conversation).toBe("c2"));

  rerender({ document: { id: "notes/a.md", title: "Note A" } });
  await waitFor(() => expect(result.current.conversation).toBe("c1"));
  // Revenir à A ne crée rien.
  expect(created()).toHaveLength(2);

  rerender({ document: undefined });
  expect(result.current.conversation).toBeUndefined();
});

it("start commence une autre conversation du document ; open reprend une ancienne, même avant d’ouvrir son document", async () => {
  conversations = [
    { id: "vieille", state: "idle", started: true, createdAt: 1, updatedAt: 1, document: { id: "a", title: "A" } },
    { id: "recente", state: "idle", started: true, createdAt: 2, updatedAt: 5, document: { id: "a", title: "A" } },
    { id: "deb", state: "idle", started: true, createdAt: 3, updatedAt: 3, document: { id: "b", title: "B" } },
  ];
  const { result, rerender } = renderHook(({ document }) => useDocumentConversation(document, agent), {
    initialProps: { document: { id: "a", title: "A" } },
  });
  await waitFor(() => expect(result.current.conversation).toBe("recente"));
  expect(created()).toHaveLength(0);

  await act(() => result.current.start());
  expect(result.current.conversation).toBe("c4");
  expect(created()).toHaveLength(1);

  act(() => result.current.open("vieille"));
  expect(result.current.conversation).toBe("vieille");

  // Depuis l’historique : la conversation de B, choisie avant que la page ouvre B.
  act(() => result.current.open("deb", "b"));
  rerender({ document: { id: "b", title: "B" } });
  await waitFor(() => expect(result.current.conversation).toBe("deb"));
  expect(created()).toHaveLength(1);
});

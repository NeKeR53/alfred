import { act, fireEvent, renderHook, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  const listeners = new Map<string, (payload: unknown) => void>();
  return {
    invoke: vi.fn(),
    listeners,
    onNativeEvent: vi.fn((event: string, listener: (payload: unknown) => void) => {
      listeners.set(event, listener);
      return () => listeners.delete(event);
    }),
  };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: native.onNativeEvent,
}));

import { forgetDomainStores } from "../../shell/domainStore";
import type { Conversation, ConversationRuntime, Turn } from "../agent/model";
import { render } from "../agent/socle.test-helper";
import { useAgents } from "../agent/store";
import { Transcript } from "../agent/Transcript";
import { type AgentTrace, placeTraces, useAlfredTraces } from "./traces";

const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };

const turn = (id: string, startedAt: number): Turn => ({
  id,
  user: { text: `Demande ${id}`, attachments: [], contexts: [] },
  items: [{ kind: "message", id: `${id}-m`, content: `Réponse ${id}` }],
  status: "done",
  startedAt,
  endedAt: startedAt + 500,
});

const trace = (id: string, at: number, patch: Partial<AgentTrace> = {}): AgentTrace => ({
  id,
  at,
  kind: "question",
  from: "veille",
  fromName: "Veille",
  to: "compta",
  toName: "Compta",
  text: `Texte ${id}`,
  ...patch,
});

const thread = (turns: Turn[]): Conversation => ({
  id: "fil-alfred",
  title: "Alfred",
  provider: "claude",
  cwd: "/espace",
  autonomy: "ask",
  createdAt: 0,
  updatedAt: 0,
  archived: false,
  unread: false,
  started: true,
  thread: true,
  turns,
});

beforeEach(() => {
  native.invoke.mockReset();
  native.listeners.clear();
  forgetDomainStores();
});

describe("traces des échanges entre agents (AP-16)", () => {
  it("se rangent entre les tours par l’heure", () => {
    const turns = [turn("t1", 1_000), turn("t2", 5_000)];
    const placed = placeTraces(turns, [trace("a", 500), trace("b", 2_000), trace("c", 4_999), trace("d", 9_000)]);
    expect(placed.before.map(({ id }) => id)).toEqual(["a"]);
    expect(placed.after.get("t1")?.map(({ id }) => id)).toEqual(["b", "c"]);
    expect(placed.after.get("t2")?.map(({ id }) => id)).toEqual(["d"]);
  });

  it("s’affichent repliées dans le fil d’Alfred, sans tour ni envoi à l’agent", async () => {
    const send = vi.fn();
    useAgents.setState({ send } as never);
    const turns = [turn("t1", 1_000), turn("t2", 5_000)];
    render(
      <Transcript
        conversation={thread(turns)}
        runtime={idle}
        traces={[
          trace("q", 2_000, { text: "Le client X a-t-il payé ?" }),
          trace("m", 6_000, {
            kind: "missionRequest",
            to: "alfred",
            toName: "Alfred",
            text: "Pour Compta : relancer X.\nRaison : facture en retard.",
          }),
        ]}
      />,
    );
    // Le nom d’un agent mène à son fil ; la ligne elle-même se déplie.
    expect(screen.getAllByRole("button", { name: "Ouvrir Veille" })).toHaveLength(2);
    expect(screen.queryByRole("button", { name: "Ouvrir Alfred" })).toBeNull();
    const lines = screen.getAllByRole("button", { name: /^Veille → /, expanded: false });
    expect(lines).toHaveLength(2);
    // Repliée : le texte ne se lit qu’au dépli.
    expect(screen.queryByText("Le client X a-t-il payé ?")).toBeNull();
    // Rangées entre les tours : la question après le premier tour, la demande de mission après le second.
    const follows = (a: Node, b: Node) => Boolean(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
    const [question, mission] = lines as [HTMLElement, HTMLElement];
    expect(follows(screen.getByText("Réponse t1"), question)).toBe(true);
    expect(follows(question, screen.getByText("Demande t2"))).toBe(true);
    expect(follows(screen.getByText("Réponse t2"), mission)).toBe(true);
    fireEvent.click(lines[0] as HTMLElement);
    await waitFor(() => expect(screen.getByText("Le client X a-t-il payé ?")).toBeTruthy());
    // Aucun tour de plus, aucun message envoyé à Alfred.
    expect(screen.getAllByText(/^Demande t/)).toHaveLength(2);
    expect(send).not.toHaveBeenCalled();
  });

  it("se lisent seulement pour le fil d’Alfred, puis à chaque trace du cœur", async () => {
    let traces = [trace("a", 1)];
    native.invoke.mockImplementation(async (command: string) => {
      if (command === "roster.traces") return traces;
      throw new Error(`Commande inattendue : ${command}`);
    });
    const other = renderHook(() => useAlfredTraces(false));
    expect(other.result.current).toEqual([]);
    expect(native.invoke).not.toHaveBeenCalled();
    other.unmount();

    const alfred = renderHook(() => useAlfredTraces(true));
    await waitFor(() => expect(alfred.result.current.map(({ id }) => id)).toEqual(["a"]));
    expect(native.invoke).toHaveBeenCalledWith("roster.traces", { limit: 100 });
    traces = [trace("a", 1), trace("b", 2)];
    vi.useFakeTimers();
    act(() => native.listeners.get("roster:trace")?.({ kind: "question" }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_100);
    });
    vi.useRealTimers();
    await waitFor(() => expect(alfred.result.current.map(({ id }) => id)).toEqual(["a", "b"]));
  });

  it("une lecture en panne garde les traces déjà lues", async () => {
    native.invoke.mockResolvedValueOnce([trace("a", 1)]).mockRejectedValue(new Error("base fermée"));
    const alfred = renderHook(() => useAlfredTraces(true));
    await waitFor(() => expect(alfred.result.current).toHaveLength(1));
    vi.useFakeTimers();
    act(() => native.listeners.get("roster:trace")?.({}));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_100);
    });
    vi.useRealTimers();
    expect(alfred.result.current).toHaveLength(1);
  });
});

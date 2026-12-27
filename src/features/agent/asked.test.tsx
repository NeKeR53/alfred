/** La question posée et la phrase dite sont des messages de la conversation (AP-159). */
import { act, fireEvent, renderHook, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  const listeners = new Map<string, Set<(payload: unknown) => void>>();
  return {
    invoke: vi.fn(),
    emit: (event: string, payload: unknown) => {
      for (const listener of listeners.get(event) ?? []) listener(payload);
    },
    onNativeEvent: vi.fn((event: string, listener: (payload: unknown) => void) => {
      const known = listeners.get(event) ?? new Set();
      listeners.set(event, known.add(listener));
      return () => known.delete(listener);
    }),
  };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: native.onNativeEvent,
}));

import { forgetDomainStores } from "../../shell/domainStore";
import { type AgentTrace, useThreadTraces } from "../roster/traces";
import { useVoice } from "../voice/store";
import { AgentChat } from "./AgentChat";
import { type Conversation, type ConversationRuntime, splitSubject, type Turn } from "./model";
import { render } from "./socle.test-helper";
import { Transcript } from "./Transcript";

const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };
const QUESTION = "Je commande ?\n\n- A. Cette nuit — Personne ne travaille\n- B. Demain matin";

const turn = (status: Turn["status"] = "done"): Turn => ({
  id: "t1",
  user: { text: "Prépare le panier", attachments: [], contexts: [] },
  items: [{ kind: "message", id: "t1-m", content: "Le panier est prêt." }],
  status,
  startedAt: 1_000,
  ...(status === "done" ? { endedAt: 3_000 } : {}),
});

const thread = (turns: Turn[]): Conversation => ({
  id: "fil",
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

const trace = (kind: "asked" | "spoken", patch: Partial<AgentTrace> = {}): AgentTrace => ({
  id: kind,
  at: 2_000,
  kind,
  from: "alfred",
  fromName: "Alfred",
  to: "user",
  toName: "user",
  text: kind === "asked" ? QUESTION : "Mails : 3 mails attendent.",
  ...patch,
});

const speakers = () => screen.queryAllByRole("button", { name: "Réécouter" });
const follows = (a: Node, b: Node) => Boolean(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);

beforeEach(() => {
  forgetDomainStores();
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string) => {
    if (command === "voice.reply.said") return [];
    if (command === "voice.reply.replay") return { spoken: true };
    return null;
  });
  useVoice.setState({ status: { enabled: true, readReplies: true } as never, said: undefined });
});

describe("question et phrase dite dans la conversation (AP-159)", () => {
  it("sont des messages d’Alfred, surlignés et réécoutables, sans carte repliée", async () => {
    render(
      <Transcript
        conversation={thread([turn()])}
        runtime={idle}
        traces={[trace("asked", { say: "Je commande ?", conversation: "fil-code" }), trace("spoken", { at: 2_500 })]}
      />,
    );
    await waitFor(() => expect(speakers()).toHaveLength(2));
    expect(screen.getByText(/Demain matin/)).toBeTruthy();
    // L’étiquette entière : son haut-parleur reste avec le premier mot, dans un morceau à part.
    expect([...document.querySelectorAll("[data-said]")].map((said) => said.textContent)).toEqual([
      "Je commande ?",
      "Mails : 3 mails attendent.",
    ]);
    expect(screen.getAllByRole("article", { name: "Alfred" })).toHaveLength(3);
    expect(screen.queryByRole("button", { name: /→|à voix haute/ })).toBeNull();
    fireEvent.click(speakers()[0] as HTMLElement);
    expect(native.invoke).toHaveBeenCalledWith("voice.reply.replay", {
      conversation: "fil-code",
      phrase: "Je commande ?",
    });
    // La voix dit plus que ce passage : le contour l’entoure quand même.
    act(() =>
      native.emit("voice:said", { conversation: "ailleurs", phrase: "C’est prêt. Je commande ?", speaking: true }),
    );
    await waitFor(() => expect(document.querySelectorAll("[data-speaking]")).toHaveLength(1));
  });

  it("une question pas dite n’est pas surlignée", () => {
    render(<Transcript conversation={thread([turn()])} runtime={idle} traces={[trace("asked")]} />);
    expect(screen.getByText("Je commande ?")).toBeTruthy();
    expect(speakers()).toHaveLength(0);
  });

  it("la question se lit pendant le tour, après lui et après une relecture, à la même place", () => {
    const asked = [trace("asked")];
    const running: ConversationRuntime = { ...idle, status: "responding" };
    const shown = () => {
      const question = screen.getByText("Je commande ?");
      expect(follows(screen.getByText("Le panier est prêt."), question)).toBe(true);
    };
    const view = render(<Transcript conversation={thread([turn("running")])} runtime={running} traces={asked} />);
    shown();
    view.rerender(<Transcript conversation={thread([turn()])} runtime={idle} traces={asked} />);
    shown();
    view.unmount();
    render(<Transcript conversation={thread([turn()])} runtime={idle} traces={asked} />);
    shown();
  });

  it("un autre fil lit ses questions, et celui d’Alfred tout", async () => {
    const other = renderHook(() => useThreadTraces("c-code", false));
    const alfred = renderHook(() => useThreadTraces("fil", true));
    await waitFor(() =>
      expect(native.invoke).toHaveBeenCalledWith("roster.traces", { limit: 100, conversation: "c-code" }),
    );
    expect(native.invoke).toHaveBeenCalledWith("roster.traces", { limit: 100 });
    other.unmount();
    alfred.unmount();
  });

  it("le fil s’affiche quand la lecture des traces ne répond jamais", () => {
    native.invoke.mockImplementation((command: string) =>
      command === "roster.traces" ? new Promise(() => undefined) : Promise.resolve(null),
    );
    render(
      <AgentChat
        conversation={thread([turn()])}
        loading={false}
        loadError={false}
        onRetryLoad={() => undefined}
        empty={null}
      />,
    );
    expect(screen.getByText("Le panier est prêt.")).toBeTruthy();
  });

  it("la marque `aloud` ne se voit jamais, même coupée pendant l’écriture", () => {
    const reply = "<say aloud>Paul arrive jeudi.</say> Détail.";
    expect(splitSubject(reply)).toMatchObject({ text: "Paul arrive jeudi. Détail.", say: "Paul arrive jeudi." });
    for (let length = 1; length <= "<say aloud>".length; length += 1)
      expect(splitSubject(`Voici. ${reply.slice(0, length)}`).text).toBe("Voici.");
  });
});

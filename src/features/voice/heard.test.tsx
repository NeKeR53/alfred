/** La phrase dite s’écrit avec son haut-parleur, sur la bonne ligne, et y reste (AP-153). */
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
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
import type { Conversation, ConversationRuntime, Turn } from "../agent/model";
import { render } from "../agent/socle.test-helper";
import { Transcript } from "../agent/Transcript";
import type { AgentTrace } from "../roster/traces";
import type { HeardPhrase } from "./api";
import { placeHeard } from "./heard";
import { useVoice } from "./store";

const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };

const turn = (id: string, startedAt: number, content: string): Turn => ({
  id,
  user: { text: `Demande ${id}`, attachments: [], contexts: [] },
  items: [{ kind: "message", id: `${id}-m`, content }],
  status: "done",
  startedAt,
  endedAt: startedAt + 500,
});

const thread = (id: string, turns: Turn[]): Conversation => ({
  id,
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

const heard = (at: number, phrase: string): HeardPhrase => ({ at, phrase, conversation: "fil", agent: "alfred" });
const speakers = () => screen.queryAllByRole("button", { name: "Réécouter" });
const reads = () => native.invoke.mock.calls.filter(([command]) => command === "voice.reply.said").length;

let journal: HeardPhrase[] = [];

beforeEach(() => {
  journal = [];
  forgetDomainStores();
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string) => {
    if (command === "voice.reply.said") return journal;
    if (command === "voice.reply.replay") return { spoken: true };
    throw new Error(`Commande inattendue : ${command}`);
  });
  useVoice.setState({ status: { enabled: true, readReplies: true } as never, said: undefined });
});

describe("phrase dite (AP-153)", () => {
  it("revient à la dernière réponse finie avant elle qui la contient, sans le nom de l’agent", () => {
    const turns = [
      { id: "a", endedAt: 10, text: "C’est fait." },
      { id: "b", endedAt: 20, text: "C’est fait. La page [recettes](alfred://page/r) est **prête**." },
      { id: "c", endedAt: 40, text: "C’est fait." },
    ];
    const placed = placeHeard(
      turns,
      [
        { at: 25, phrase: "C’est fait." },
        { at: 26, phrase: "T3 Code : La page recettes est prête." },
        { at: 41, phrase: "Jamais écrite." },
      ],
      (item) => item.text,
    );
    expect([...placed]).toEqual([["b", "La page recettes est prête."]]);
  });

  it("sans marque et avec du gras, garde son haut-parleur après la phrase suivante, en une seule lecture", async () => {
    journal = [heard(1_600, "Il est 18 h 42 à Tokyo.")];
    const turns = [turn("t1", 1_000, "Il est **18 h 42** à Tokyo."), turn("t2", 2_000, "Le panier est prêt.")];
    render(<Transcript conversation={thread("fil", turns)} runtime={idle} />);
    await waitFor(() => expect(speakers()).toHaveLength(1));
    expect(reads()).toBe(1);
    journal = [...journal, heard(2_600, "Le panier est prêt.")];
    act(() => native.emit("voice:said", { conversation: "fil", phrase: "Le panier est prêt.", speaking: true }));
    await waitFor(() => expect(reads()).toBe(2), { timeout: 2_000 });
    await waitFor(() => expect(speakers()).toHaveLength(2));
    fireEvent.click(speakers()[0] as HTMLElement);
    expect(native.invoke).toHaveBeenCalledWith("voice.reply.replay", {
      conversation: "fil",
      phrase: "Il est 18 h 42 à Tokyo.",
    });
  });

  it("une phrase dite est un message avec son haut-parleur ; une réponse d’agent se lit sans ses marques", async () => {
    const phrase = "T3 Code : J’ai rangé les deux fichiers.";
    const trace = (id: string, patch: Partial<AgentTrace>): AgentTrace => ({
      id,
      at: 2_000,
      kind: "spoken",
      from: "t3",
      fromName: "T3 Code",
      to: "user",
      toName: "user",
      text: phrase,
      ...patch,
    });
    const report = [
      "<!-- sujet : Fichiers | Vous avez demandé de ranger. -->",
      "Voici. <say>Rangé.</say>",
      "",
      "```alfred-report",
      '{ "status": "done" }',
      "```",
    ].join("\n");
    render(
      <Transcript
        conversation={thread("fil", [turn("t1", 1_000, "Confié.")])}
        runtime={idle}
        traces={[trace("s", {}), trace("r", { kind: "answer", to: "alfred", toName: "Alfred", text: report })]}
      />,
    );
    await waitFor(() => expect(speakers()).toHaveLength(1));
    // Aucune carte « vers vous » : la seule ligne repliée est la réponse entre agents.
    expect(screen.queryByRole("button", { name: /→ user|à voix haute/ })).toBeNull();
    // La phrase se dit depuis la conversation de l’agent, avec plus que ce message : il l’entoure quand même.
    act(() =>
      native.emit("voice:said", { conversation: "agent:t3", phrase: `${phrase} Je commande ?`, speaking: true }),
    );
    await waitFor(() => expect(document.querySelector("[data-speaking]")).toBeTruthy());
    fireEvent.click(speakers()[0] as HTMLElement);
    // Redite telle quelle : le nom n’est pas ajouté une seconde fois.
    expect(native.invoke).toHaveBeenCalledWith("voice.reply.replay", { conversation: "fil", phrase });
    fireEvent.click(screen.getByRole("button", { name: /^T3 Code → Alfred/ }));
    await waitFor(() => expect(screen.getByText("Voici. Rangé.")).toBeTruthy());
    expect(document.body.textContent).not.toMatch(/<say>|sujet :|alfred-report|"status"/);
  });

  it("une lecture du journal en panne ne retire rien", async () => {
    journal = [heard(1_600, "Il est midi.")];
    render(<Transcript conversation={thread("panne", [turn("t1", 1_000, "Il est midi.")])} runtime={idle} />);
    await waitFor(() => expect(speakers()).toHaveLength(1));
    native.invoke.mockRejectedValue(new Error("base fermée"));
    act(() => native.emit("voice:said", { conversation: "panne", phrase: "Il est midi.", speaking: false }));
    await waitFor(() => expect(reads()).toBe(2), { timeout: 2_000 });
    expect(speakers()).toHaveLength(1);
  });
});

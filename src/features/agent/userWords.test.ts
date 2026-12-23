import { beforeEach, expect, it, vi } from "vitest";

const calls: [string, Record<string, unknown>][] = [];
let answer: () => Promise<unknown>;
vi.mock("../../lib/native", () => ({
  inTauri: false,
  onNativeEvent: () => () => undefined,
  invoke: (command: string, args: Record<string, unknown>) => {
    calls.push([command, args]);
    return command === "pill.typed" ? answer() : Promise.resolve(null);
  },
}));

import type { Conversation } from "./model";
import { useAgents } from "./store";
import { sendAnswer, sendUserWords } from "./userWords";

const pill = () => calls.filter(([command]) => command.startsWith("pill."));
const thread = (provider: string) =>
  ({ id: "c1", provider, agent: "mails", thread: true, turns: [{ startedAt: 10 }, { startedAt: 42 }] }) as Conversation;

beforeEach(() => {
  calls.length = 0;
  answer = () => Promise.resolve("q1");
  useAgents.setState({ headers: [], loaded: { c1: thread("claude") } });
});

it.each(["claude", "codex", "opencode"])(
  "répondre dans le fil retire la question de la pastille, sans attendre l’envoi (%s, AP-130)",
  async (provider) => {
    useAgents.setState({ loaded: { c1: thread(provider) } });
    let sent: () => void = () => undefined;
    const sending = sendUserWords("c1", "14 h", () => new Promise((resolve) => (sent = resolve)));
    expect(pill()).toEqual([
      ["pill.typed", { conversation: "c1", agent: "mails", thread: true, since: 42, text: "14 h" }],
    ]);
    sent();
    await sending;
    await vi.waitFor(() => expect(pill()[1]).toEqual(["pill.typed.sent", { question: "q1", sent: true }]));
  },
);

it("un envoi refusé rend la question, et l’erreur remonte à la saisie", async () => {
  await expect(sendUserWords("c1", "14 h", () => Promise.reject(new Error("Service arrêté.")))).rejects.toThrow(
    "Service arrêté.",
  );
  await vi.waitFor(() => expect(pill()[1]).toEqual(["pill.typed.sent", { question: "q1", sent: false }]));
});

it("la pastille qui ne répond jamais ne retient pas le message", async () => {
  answer = () => new Promise(() => undefined);
  const send = vi.fn(() => Promise.resolve());
  await sendAnswer("c1", "14 h", send);
  expect(send).toHaveBeenCalledOnce();
  expect(pill()).toHaveLength(1);
});

it("sans question à laquelle répondre, rien d’autre ne part", async () => {
  answer = () => Promise.resolve(null);
  await sendUserWords("c1", "relève mes mails", () => Promise.resolve());
  await Promise.resolve();
  expect(pill()).toHaveLength(1);
});

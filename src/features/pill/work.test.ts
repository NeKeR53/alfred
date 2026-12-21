/**
 * Travail des agents suivi pour la pastille (`pill.work`) : ce qui part au cœur, une seule fois par changement et dans
 * l’ordre, même quand le cœur est lent ou ne répond jamais.
 */
import { afterEach, beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
}));

import { invoke } from "../../lib/native";
import { useShell } from "../../shell/store";
import type { Conversation, ConversationRuntime } from "../agent/model";
import { useAgents } from "../agent/store";
import { bindWork, planStep } from "./work";

type Plan = NonNullable<Conversation["plan"]>;

const plan = (...statuses: Plan[number]["status"][]): Plan =>
  statuses.map((status, index) => ({ text: ["Lire", "Écrire la page", "Vérifier"][index] ?? "Finir", status }));

let sent: Record<string, unknown>[];
let answer: () => Promise<unknown>;
let stop: () => void;

function work(id: string, conversation: Partial<Conversation> & { turn?: string } = {}, status = "responding") {
  const { turn = "t1", ...rest } = conversation;
  useAgents.setState((state) => ({
    loaded: { ...state.loaded, [id]: { id, turns: [{ id: turn }], ...rest } as unknown as Conversation },
    runtime: { ...state.runtime, [id]: { status, planLive: true, queued: [] } as unknown as ConversationRuntime },
  }));
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  sent = [];
  answer = async () => null;
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command !== "pill.work") return Promise.resolve(null);
    sent.push(args as Record<string, unknown>);
    return answer();
  });
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  useShell.setState({ view: { kind: "agent" } });
  useAgents.setState({ loaded: {}, runtime: {}, activeId: null });
  stop = bindWork();
});

afterEach(() => {
  stop();
  vi.restoreAllMocks();
});

it("met l’étape en mots sans rien couper", () => {
  expect(planStep(plan("completed", "inProgress", "pending"))).toEqual({
    label: "2/3 · Écrire la page",
    progress: 1 / 3,
  });
  const long = "Relire les quarante tickets du sprint en cours";
  expect(planStep([{ text: long, status: "inProgress" }])).toEqual({
    label: "Étape 1 sur 1",
    detail: long,
    progress: 0,
  });
  expect(planStep(plan("completed"))).toBeNull();
});

it("dit le début, chaque étape, puis la fin ; un fragment de réponse n’envoie rien", async () => {
  work("c1", { agent: "builder" });
  await settle();
  work("c1", { agent: "builder", preview: "un fragment" });
  await settle();
  work("c1", { agent: "builder", plan: plan("completed", "inProgress") });
  await settle();
  work("c1", { agent: "builder", plan: plan("completed", "inProgress") }, "idle");
  await settle();
  const worker = { id: "builder", name: "Builder" };
  expect(sent).toEqual([
    { conversation: "c1", worker, step: { label: "Builder travaille" } },
    { conversation: "c1", worker, step: { label: "2/2 · Écrire la page", progress: 0.5 } },
    { conversation: "c1", worker },
  ]);
});

it("un délégué nomme sa coordinatrice ; un passage d’automatisation a déjà son activité", async () => {
  work("d1", { parent: "coord", agent: "builder" });
  work("a1", { turn: "automation-r1" });
  await settle();
  expect(sent).toEqual([expect.objectContaining({ conversation: "d1", coordinator: "coord" })]);
});

it("la conversation regardée n’est pas doublée : elle paraît quand on quitte la fenêtre ou la page", async () => {
  vi.mocked(document.hasFocus).mockReturnValue(true);
  useAgents.setState({ activeId: "c1" });
  work("c1");
  await settle();
  expect(sent).toEqual([]);
  vi.mocked(document.hasFocus).mockReturnValue(false);
  window.dispatchEvent(new Event("blur"));
  await settle();
  expect(sent).toHaveLength(1);
  vi.mocked(document.hasFocus).mockReturnValue(true);
  window.dispatchEvent(new Event("focus"));
  await settle();
  expect(sent[1]).not.toHaveProperty("step");
  useShell.setState({ view: { kind: "activity" } as never });
  await settle();
  expect(sent[2]).toHaveProperty("step");
});

it("la demande de la pastille se suit même regardée, et se ferme avant le message suivant", async () => {
  vi.mocked(document.hasFocus).mockReturnValue(true);
  useAgents.setState({ activeId: "c1" });
  work("c1", { turn: "pill-r1" });
  await settle();
  useAgents.setState({ activeId: "autre" });
  work("c1", { turn: "t2" });
  await settle();
  expect(sent.map(({ pill, step }) => [pill, Boolean(step)])).toEqual([
    [true, true],
    [true, false],
    [undefined, true],
  ]);
});

it("un cœur lent reçoit tout dans l’ordre, avec la dernière étape seulement", async () => {
  const free: (() => void)[] = [];
  answer = () => new Promise((resolve) => free.push(() => resolve(null)));
  work("c1");
  work("c1", { plan: plan("inProgress", "pending") });
  work("c1", { plan: plan("completed", "inProgress") });
  work("c1", {}, "idle");
  await settle();
  expect(sent).toHaveLength(1);
  for (let index = 0; index < 3; index += 1) {
    free[index]?.();
    await settle();
  }
  expect(sent.map((payload) => (payload.step as { label: string } | undefined)?.label)).toEqual([
    "Alfred travaille",
    "2/2 · Écrire la page",
    undefined,
  ]);
});

it("un cœur qui ne répond jamais, ou qui refuse, ne retient pas les autres conversations", async () => {
  answer = () => new Promise(() => undefined);
  work("c1");
  work("c2");
  await settle();
  expect(sent.map(({ conversation }) => conversation)).toEqual(["c1", "c2"]);

  vi.spyOn(console, "warn").mockImplementation(() => undefined);
  answer = () => Promise.reject(new Error("refusé"));
  work("c3");
  await settle();
  work("c3", {}, "idle");
  await settle();
  expect(sent.filter(({ conversation }) => conversation === "c3")).toHaveLength(2);
});

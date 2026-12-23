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

import { messages } from "../../i18n";
import { invoke } from "../../lib/native";
import { forgetDomainStores } from "../../shell/domainStore";
import { useShell } from "../../shell/store";
import type { Conversation, ConversationRuntime } from "../agent/model";
import { useAgents } from "../agent/store";
import { type RosterAgent, rosterStore } from "../roster/store";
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
    loaded: {
      ...state.loaded,
      [id]: {
        id,
        title: "Lire les mails",
        turns: [{ id: turn, user: { text: "", contexts: [] } }],
        ...rest,
      } as unknown as Conversation,
    },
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

it("met l’étape en mots sans rien couper ; le plan entier part avec elle (AP-129)", () => {
  const steps = plan("completed", "inProgress", "pending");
  expect(planStep(steps)).toEqual({ label: "2/3 · Écrire la page", progress: 1 / 3, plan: steps });
  const long = "Relire les quarante tickets du sprint en cours";
  expect(planStep([{ text: long, status: "inProgress" }])).toEqual({
    label: "Étape 1 sur 1",
    detail: long,
    progress: 0,
    plan: [{ text: long, status: "inProgress" }],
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
  const task = { conversation: "c1", worker: { id: "builder", name: "Builder" } };
  expect(sent).toEqual([
    { ...task, step: { label: "Builder travaille" } },
    { ...task, step: { label: "2/2 · Écrire la page", progress: 0.5, plan: plan("completed", "inProgress") } },
    task,
  ]);
});

it("l’icône du menu part avec le travail de l’agent (AP-52)", async () => {
  rosterStore.set({ agents: [{ id: "mails", name: "Mails", icon: "mail" } as RosterAgent], creator: false });
  work("c1", { agent: "mails" });
  await settle();
  expect(sent[0]).toMatchObject({ worker: { id: "mails", name: "Mails", icon: "mail" } });
  forgetDomainStores();
});

it("un délégué nomme sa coordinatrice ; un passage d’automatisation compte parmi les tâches, sans autre activité", async () => {
  work("d1", { parent: "coord", agent: "builder", taskKey: "page-builds" });
  work("a1", {
    turn: "automation-r1",
    agent: "mails",
    title: "Tri du matin (2)",
    origin: {
      title: messages().automations.conversationOrigin("Tri du matin"),
      reference: "automation:tri",
    },
  } as Partial<Conversation>);
  await settle();
  expect(sent).toEqual([
    expect.objectContaining({ conversation: "d1", coordinator: "coord", title: "page-builds" }),
    expect.objectContaining({ conversation: "a1", quiet: true, title: "Tri du matin" }),
  ]);
});

it("la conversation regardée reste une tâche de son agent, sans activité (AP-50)", async () => {
  vi.mocked(document.hasFocus).mockReturnValue(true);
  useAgents.setState({ activeId: "c1" });
  work("c1");
  await settle();
  expect(sent.at(-1)).toMatchObject({ quiet: true, step: { label: "Alfred travaille" } });
  vi.mocked(document.hasFocus).mockReturnValue(false);
  window.dispatchEvent(new Event("blur"));
  await settle();
  expect(sent.at(-1)).not.toHaveProperty("quiet");
  vi.mocked(document.hasFocus).mockReturnValue(true);
  window.dispatchEvent(new Event("focus"));
  await settle();
  expect(sent.at(-1)).toHaveProperty("quiet", true);
  useShell.setState({ view: { kind: "activity" } as never });
  await settle();
  expect(sent.at(-1)).not.toHaveProperty("quiet");
  expect(sent).toHaveLength(4);
});

it("dans le fil d’un agent, la demande part pour Alfred seul, sur une ligne, sans titre (AP-121)", async () => {
  const turns = [
    { id: "t1", user: { text: "Lis mes dix derniers mails\net dis-moi", attachments: [], contexts: [] }, items: [] },
  ] as never;
  work("fil", { thread: true, agent: "mails", turns });
  await settle();
  expect(sent[0]).toMatchObject({ asked: "Lis mes dix derniers mails" });
  expect(sent[0]).not.toHaveProperty("title");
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

it("un fil regardé est dit lu au cœur, une fois ; sans le focus, rien ne part (AP-103)", async () => {
  const seen = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "pill.seen")
      .map(([, args]) => args);
  work("c1", {}, "idle");
  useAgents.setState({ activeId: "c1" });
  expect(seen()).toEqual([]);
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  window.dispatchEvent(new Event("focus"));
  window.dispatchEvent(new Event("focus"));
  expect(seen()).toEqual([{ conversation: "c1", agent: "alfred" }]);
});

it("un fil quitté est dit au cœur : ce qui y arrive repasse par la pastille (AP-116)", () => {
  const left = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "pill.left")
      .map(([, args]) => args);
  work("c1", {}, "idle");
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  useAgents.setState({ activeId: "c1" });
  window.dispatchEvent(new Event("focus"));
  const before = left().length;
  focus.mockReturnValue(false);
  window.dispatchEvent(new Event("blur"));
  window.dispatchEvent(new Event("blur"));
  expect(left().slice(before)).toEqual([{ conversation: "c1" }]);
});

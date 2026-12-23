import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  invoke: vi.fn(),
  onNativeEvent: vi.fn(),
}));

const created: Array<Record<string, unknown>> = [];
const sent: Array<{ id: string; message: { text: string; contexts: Array<{ title: string; text: string }> } }> = [];
const cancelled: string[] = [];
let finish: ((turn: unknown) => void) | undefined;
const loaded: Record<string, { archived: boolean; turns: Array<{ id: string }> }> = {};
const listeners = new Set<(state: { loaded: typeof loaded }) => void>();
const headers: Array<Record<string, unknown>> = [];
const queued: string[] = [];
let sentOptions: unknown;
const runtime: Record<string, { status: string; queued: unknown[] }> = {};

vi.mock("../agent/store", () => ({
  useAgents: {
    subscribe: (listener: (state: { loaded: typeof loaded }) => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    getState: () => ({
      loaded,
      runtime,
      ready: true,
      headers,
      defaults: { provider: "claude", autonomy: "ask", models: {} },
      ensureLoaded: async () => undefined,
      unqueue: (_id: string, queuedId: string) => {
        const index = queued.indexOf(queuedId);
        if (index < 0) return undefined;
        queued.splice(index, 1);
        return {};
      },
      create: (options: Record<string, unknown>) => {
        created.push(options);
        return { id: options.id };
      },
      send: async (
        id: string,
        message: { text: string; contexts: Array<{ title: string; text: string }> },
        options?: { messageId?: string },
      ) => {
        sent.push({ id, message });
        sentOptions = options;
        if (options?.messageId) queued.push(options.messageId);
      },
      cancel: async (id: string) => {
        cancelled.push(id);
      },
    }),
  },
  waitForTurn: () =>
    new Promise((resolve) => {
      finish = resolve;
    }),
}));

vi.mock("../agent/model", async (original) => ({
  ...(await original<typeof import("../agent/model")>()),
  lastAssistantText: (turn: { text: string }) => turn.text,
}));

let rule: { choice?: unknown; allow?: (model: { provider: string; model?: string }) => boolean; secret: boolean } = {
  secret: false,
};
let pageChoice: unknown = null;
vi.mock("../agent/moduleModel", () => ({
  moduleOf: (reference: string) => reference.split("/")[0],
  moduleRule: async () => rule,
}));
vi.mock("../agent/pageChoices", () => ({ loadPageChoice: async () => pageChoice }));
vi.mock("../agent/panel/agentPreferences", () => ({
  useAgentPreferences: { getState: () => ({ status: "ready", values: { pageModel: null } }) },
}));

import { invoke } from "../../lib/native";
import { rosterStore } from "../roster/store";
import {
  type AgentRunPage,
  type AgentRunRequest,
  bindAutomationAgents,
  haltPassage,
  letOwnerClaimFirst,
  runAgentRequest,
  runsHere,
} from "./agentRuns";

const request: AgentRunRequest = {
  requestId: "r1",
  conversation: "auto-1",
  automation: "relances",
  name: "Relances",
  cwd: "/espace/.alfred/automations/relances",
  text: "Relance les impayés.\n\nPersonne ne regarde.",
  context: { from: "outils/echo", data: { client: "acme" } },
  maxMinutes: 5,
};

beforeEach(() => {
  queued.length = 0;
  headers.length = 0;
  for (const key of Object.keys(loaded)) delete loaded[key];
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockResolvedValue(null);
  created.length = 0;
  sent.length = 0;
  cancelled.length = 0;
  finish = undefined;
  rule = { secret: false };
  pageChoice = null;
});

it("ouvre une conversation neuve, marquée par l’automatisation, et rend son dernier message", async () => {
  const never = () => new Promise<void>(() => undefined);
  const running = runAgentRequest(request, never);
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  expect(created[0]).toMatchObject({
    id: "auto-1",
    title: "Relances · automatisation",
    cwd: "/espace/.alfred/automations/relances",
    autonomy: "ask",
    origin: { reference: "automation:relances", title: "l’automatisation « Relances »" },
  });
  expect(sent[0]?.message.text).toBe(request.text);
  expect(sent[0]?.message.contexts[0]?.title).toBe("Données du déclencheur");
  expect(JSON.parse(sent[0]?.message.contexts[0]?.text ?? "null")).toEqual(request.context);
  finish?.({ status: "done", text: "Trois relances envoyées." });
  expect(await running).toEqual({ conversation: "auto-1", status: "done", text: "Trois relances envoyées." });
});

it("un passage prend le mode d’Alfred, sauf si l’utilisateur a limité l’agent (AP-68)", async () => {
  const now = async () => undefined;
  const modeOf = async (...threads: Array<Record<string, unknown>>) => {
    headers.splice(0, headers.length, ...threads.map((thread) => ({ thread: true, turns: [], ...thread })));
    created.length = 0;
    await runAgentRequest({ ...request, agent: "mails" }, now);
    return created[0]?.autonomy;
  };
  expect(await modeOf()).toBe("ask");
  expect(await modeOf({ id: "a", autonomy: "auto" })).toBe("auto");
  expect(await modeOf({ id: "a", autonomy: "workspace" })).toBe("ask");
  expect(await modeOf({ id: "a", autonomy: "auto" }, { id: "m", agent: "mails", autonomy: "workspace" })).toBe(
    "workspace",
  );
  expect(await modeOf({ id: "m", agent: "mails", autonomy: "strict" })).toBe("workspace");
});

it("un passage prend les autorisations de la fiche avant celles d’Alfred ; « Toujours demander » reste dans son dossier (AP-100)", async () => {
  const modeOf = async (autonomy: string | null) => {
    rosterStore.useStore.setState({ data: { agents: [{ id: "mails", builtIn: false, autonomy }] } } as never);
    headers.splice(0, headers.length, { id: "a", thread: true, turns: [], autonomy: "auto" } as never);
    created.length = 0;
    await runAgentRequest({ ...request, agent: "mails" }, async () => undefined);
    return created[0]?.autonomy;
  };
  expect(await modeOf("ask")).toBe("ask");
  expect(await modeOf("strict")).toBe("workspace");
  expect(await modeOf(null)).toBe("auto");
  rosterStore.useStore.setState({ data: undefined });
});

it("arrête la conversation à la durée maximale", async () => {
  let elapsed: number | undefined;
  const answer = await runAgentRequest(request, async (ms) => {
    elapsed = ms;
  });
  expect(elapsed).toBe(5 * 60_000);
  expect(answer).toEqual({ conversation: "auto-1", status: "timeout", text: "" });
  expect(cancelled).toEqual(["auto-1"]);
});

const existing: AgentRunRequest = {
  ...request,
  requestId: "r2",
  conversation: "conv-test",
  existing: true,
  title: "Conversation d’essai",
  cwd: undefined,
};

it("poste dans une conversation existante, attend son tour, et ne pose le périmètre que pendant ce tour", async () => {
  loaded["conv-test"] = { archived: false, turns: [{ id: "tour-utilisateur" }] };
  const never = () => new Promise<void>(() => undefined);
  const running = runAgentRequest(existing, never);
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  expect(created).toHaveLength(0);
  expect(sent[0]?.id).toBe("conv-test");
  expect(sent[0]?.message.text.startsWith("Depuis l’automatisation « Relances » :")).toBe(true);
  expect(sentOptions).toEqual({ messageId: "automation-r2" });
  // Le tour de l’utilisateur finit d’abord : le passage attend le sien.
  finish?.({ id: "tour-utilisateur", status: "done", text: "autre" });
  await Promise.resolve();
  expect(vi.mocked(invoke)).not.toHaveBeenCalledWith("automations.agentScope", expect.anything());
  // Son tour commence : le périmètre est posé ; il finit : le périmètre est rendu.
  loaded["conv-test"].turns.push({ id: "automation-r2" });
  for (const listener of listeners) listener({ loaded });
  await vi.waitFor(() => expect(finish).toBeDefined());
  await vi.waitFor(() =>
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("automations.agentScope", {
      conversation: "conv-test",
      automation: "relances",
      on: true,
    }),
  );
  finish?.({ id: "automation-r2", status: "done", text: "Noté." });
  expect(await running).toEqual({ conversation: "conv-test", status: "done", text: "Noté." });
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("automations.agentScope", {
    conversation: "conv-test",
    automation: "relances",
    on: false,
  });
});

it("sort le message de la file à la durée maximale, sans toucher au tour de l’utilisateur", async () => {
  loaded["conv-test"] = { archived: false, turns: [{ id: "tour-utilisateur" }] };
  const answer = await runAgentRequest(existing, async () => undefined);
  expect(answer.status).toBe("timeout");
  expect(queued).toEqual([]);
  expect(cancelled).toEqual([]);
});

it("échoue clairement sur une conversation archivée ou supprimée", async () => {
  loaded["conv-test"] = { archived: true, turns: [] };
  expect(await runAgentRequest(existing)).toEqual({
    conversation: "conv-test",
    status: "gone",
    text: "",
    error: "Passage impossible : la conversation « Conversation d’essai » est archivée.",
  });
  delete loaded["conv-test"];
  expect((await runAgentRequest(existing)).error).toContain("a été supprimée");
  expect(sent).toHaveLength(0);
});

it("reconnaît la fenêtre où la conversation tourne", () => {
  // Un tour enregistré « en cours » ne suffit pas : il peut tourner dans une autre fenêtre.
  loaded["conv-test"] = { archived: false, turns: [{ id: "t1", status: "running" } as { id: string }] };
  expect(runsHere("conv-test")).toBe(false);
  runtime["conv-test"] = { status: "running", queued: [] };
  expect(runsHere("conv-test")).toBe(true);
  runtime["conv-test"] = { status: "idle", queued: [{}] };
  expect(runsHere("conv-test")).toBe(true);
  delete runtime["conv-test"];
});

const target: AgentRunPage = {
  reference: "meteo/accueil",
  title: "Météo",
  declared: { provider: "claude", model: "sonnet", effort: null },
  document: { id: "2026/rapport.md", title: "Rapport" },
};
const page: AgentRunRequest = { ...request, requestId: "r3", conversation: "auto-3", cwd: undefined, page: target };

it("ouvre une conversation de la page, réglée comme elle, sur son document", async () => {
  const never = () => new Promise<void>(() => undefined);
  const running = runAgentRequest(page, never);
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  expect(created[0]).toEqual({
    id: "auto-3",
    title: "Relances · automatisation",
    provider: "claude",
    model: "sonnet",
    effort: undefined,
    cwd: "",
    autonomy: "workspace",
    origin: {
      reference: "meteo/accueil",
      title: "Météo",
      agent: true,
      document: { id: "2026/rapport.md", title: "Rapport" },
    },
  });
  expect(sent[0]?.message.contexts.map((context) => context.title)).toEqual([
    "Document de la page",
    "Données du déclencheur",
  ]);
  expect(sent[0]?.message.contexts[0]?.text).toContain("« Rapport »");
  finish?.({ status: "done", text: "Point fait." });
  expect(await running).toEqual({ conversation: "auto-3", status: "done", text: "Point fait." });
});

it("prend le modèle choisi pour la page avant celui qu’elle prévoit", async () => {
  pageChoice = { provider: "codex", model: "gpt-5" };
  const running = runAgentRequest({ ...page, page: { ...target, document: null } }, () => new Promise(() => undefined));
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  expect(created[0]).toMatchObject({ provider: "codex", model: "gpt-5" });
  expect(created[0]?.origin).not.toHaveProperty("document");
  finish?.({ status: "done", text: "" });
  await running;
});

it("refuse un module secret sans modèle secret, sans ouvrir de conversation", async () => {
  rule = { secret: true, allow: () => false };
  const answer = await runAgentRequest(page);
  expect(answer.status).toBe("error");
  expect(answer.error).toContain("n’est pas un modèle secret");
  expect(created).toHaveLength(0);
  expect(sent).toHaveLength(0);
});

it("laisse à une conversation de page son périmètre", async () => {
  loaded["conv-test"] = { archived: false, turns: [] };
  const running = runAgentRequest({ ...existing, pageAgent: true }, () => new Promise(() => undefined));
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  loaded["conv-test"].turns.push({ id: "automation-r2" });
  for (const listener of listeners) listener({ loaded });
  finish?.({ id: "automation-r2", status: "done", text: "Noté." });
  expect(await running).toMatchObject({ status: "done" });
  expect(vi.mocked(invoke)).not.toHaveBeenCalledWith("automations.agentScope", expect.anything());
});

it("étape agent (A-21) : la conversation est celle de l’agent nommé, avec les données de l’automatisation", async () => {
  const never = () => new Promise<void>(() => undefined);
  const running = runAgentRequest(
    { ...request, agent: "mails", stepData: true, context: { mail: { sujet: "Facture" } } },
    never,
  );
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  expect(created[0]).toMatchObject({ id: "auto-1", agent: "mails", autonomy: "ask" });
  expect(sent[0]?.message.contexts[0]?.title).toBe("Données de l’automatisation");
  expect(JSON.parse(sent[0]?.message.contexts[0]?.text ?? "null")).toEqual({ mail: { sujet: "Facture" } });
  finish?.({ status: "done", text: "Réponse prête." });
  expect((await running).status).toBe("done");
});

it("arrête le passage depuis le fil (AP-66) : l’agent est coupé, et le passage rend « arrêté »", async () => {
  const never = () => new Promise<void>(() => undefined);
  const running = runAgentRequest({ ...request, conversation: "auto-9" }, never);
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  haltPassage("auto-9");
  expect(await running).toEqual({ conversation: "auto-9", status: "cancelled", text: "" });
  expect(cancelled).toEqual(["auto-9"]);
});

it("arrêté pendant qu’il attend son tour, le passage sort de la file sans couper l’utilisateur (AP-66)", async () => {
  loaded["conv-arret"] = { archived: false, turns: [{ id: "tour-utilisateur" }] };
  const running = runAgentRequest({ ...existing, conversation: "conv-arret" }, () => new Promise(() => undefined));
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  haltPassage("conv-arret");
  expect((await running).status).toBe("cancelled");
  expect(queued).toEqual([]);
  expect(cancelled).toEqual([]);
});

it("une demande pour une conversation au repos partout part tout de suite ; sinon elle attend 1,5 s", async () => {
  vi.useFakeTimers();
  try {
    const waited = async (idle: () => Promise<unknown>) => {
      vi.mocked(invoke).mockImplementation(idle);
      const start = Date.now();
      const waiting = letOwnerClaimFirst("fil-alfred");
      await vi.runAllTimersAsync();
      await waiting;
      return Date.now() - start;
    };
    expect(await waited(async () => true)).toBe(0);
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("ui.idle", { conversation: "fil-alfred" });
    // Une autre fenêtre la fait tourner, ou le cœur ne sait pas le dire.
    expect(await waited(async () => false)).toBe(1500);
    expect(await waited(() => Promise.reject(new Error("commande inconnue")))).toBe(1500);
    // Elle tourne ici : la fenêtre la réserve sans rien demander.
    runtime["fil-alfred"] = { status: "running", queued: [] };
    vi.mocked(invoke).mockClear();
    expect(await waited(async () => false)).toBe(0);
    expect(vi.mocked(invoke)).not.toHaveBeenCalled();
  } finally {
    delete runtime["fil-alfred"];
    vi.useRealTimers();
  }
});

it("la fenêtre dit au cœur ses conversations qui tournent, une fois par changement", () => {
  const told = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "ui.running")
      .map(([, args]) => (args as { conversations: string[] }).conversations);
  bindAutomationAgents();
  const change = () => {
    for (const listener of listeners) (listener as (...states: unknown[]) => void)({ runtime: {}, loaded }, { loaded });
  };
  runtime.a = { status: "running", queued: [] };
  runtime.b = { status: "idle", queued: [] };
  change();
  change();
  runtime.b = { status: "idle", queued: ["suite"] };
  change();
  delete runtime.a;
  delete runtime.b;
  change();
  expect(told()).toEqual([["a"], ["a", "b"], []]);
});

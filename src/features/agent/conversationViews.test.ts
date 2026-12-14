import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppInfo, Snapshot } from "../../lib/types";
import { selectionOf } from "../../shell/frameBridge";
import { useShell } from "../../shell/store";
import { answerViewRequest, sendFromView, setViewOpen, viewHost } from "./conversationViews";
import { createSession, type HarnessSession, type SessionOptions } from "./harness";
import { resetAgentEngine, useAgents } from "./store";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn(), onNativeEvent: vi.fn() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: native.onNativeEvent,
}));
vi.mock("./harness", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./harness")>()),
  createSession: vi.fn(),
}));

let commands: Array<[string, Record<string, unknown> | undefined]>;
let sessions: Array<{ options: SessionOptions; send: ReturnType<typeof vi.fn> }>;

beforeEach(() => {
  commands = [];
  sessions = [];
  native.onNativeEvent.mockReturnValue(() => undefined);
  native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    commands.push([command, args]);
    if (command === "agentModules.bind")
      return { module: args?.module, instructions: "Consignes du module presentations" };
    if (command === "space.turnStart") return { tree: null, reason: "pas de git" };
    return null;
  });
  vi.mocked(createSession).mockImplementation(async (options) => {
    const send = vi.fn(async () => undefined);
    sessions.push({ options, send });
    return {
      send,
      steer: vi.fn(async () => undefined),
      answer: vi.fn(async () => undefined),
      stopTask: vi.fn(async () => undefined),
      cancel: vi.fn(async () => undefined),
      close: vi.fn(async () => options.onEvent({ type: "status", status: "closed" })),
    } as unknown as HarnessSession;
  });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    info: { serverPort: 4100 } as AppInfo,
    view: { kind: "agent" },
  });
  resetAgentEngine();
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: true, follow: {} });
});

const start = (module?: string) =>
  useAgents.getState().create({ provider: "codex", model: "gpt-5", autonomy: "ask", ...(module ? { module } : {}) }).id;
const conversation = (id: string) => useAgents.getState().loaded[id]!;

describe("conversation Alfred liée à un module", () => {
  it("lie la conversation à son module avant la session, et prend ses consignes", async () => {
    const id = start("presentations");
    await useAgents.getState().send(id, { text: "Crée-moi un PowerPoint", attachments: [], contexts: [] });
    expect(commands).toContainEqual([
      "agentModules.bind",
      {
        conversation: id,
        module: "presentations",
        provider: "codex",
        model: "gpt-5",
        effort: undefined,
        autonomy: "ask",
      },
    ]);
    expect(sessions.at(-1)!.options.instructions).toContain("Consignes du module presentations");
  });

  it("prend les réglages que le cœur rend après ce qu’impose le module", async () => {
    const id = start("presentations");
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      commands.push([command, args]);
      if (command === "agentModules.bind")
        return {
          module: args?.module,
          instructions: "Consignes",
          agent: { provider: "claude", model: "opus", effort: "high", autonomy: "strict" },
        };
      if (command === "space.turnStart") return { tree: null, reason: "pas de git" };
      return null;
    });
    await useAgents.getState().send(id, { text: "Bonjour", attachments: [], contexts: [] });
    expect(conversation(id)).toMatchObject({ provider: "claude", model: "opus", effort: "high", autonomy: "strict" });
    expect(sessions.at(-1)!.options).toMatchObject({
      provider: "claude",
      model: "opus",
      effort: "high",
      autonomy: "strict",
    });
  });

  it("ne lie rien sans module", async () => {
    const id = start();
    await useAgents.getState().send(id, { text: "Bonjour", attachments: [], contexts: [] });
    expect(commands.some(([command]) => command === "agentModules.bind")).toBe(false);
  });
});

describe("vue de conversation", () => {
  it("s’ouvre avec ses données, se met à jour, se ferme et se rouvre, enregistrée avec la conversation", async () => {
    const id = start("presentations");
    await answerViewRequest({
      action: "open",
      conversation: id,
      view: "presentations/apercu",
      title: "Aperçu",
      data: { fichier: "f_1" },
    });
    expect(conversation(id).view).toMatchObject({
      view: "presentations/apercu",
      title: "Aperçu",
      data: { fichier: "f_1" },
    });
    expect(selectionOf(viewHost(id))).toEqual({ fichier: "f_1" });

    await answerViewRequest({
      action: "open",
      conversation: id,
      view: "presentations/apercu",
      title: "Bilan T4",
      data: { fichier: "f_2" },
    });
    expect(selectionOf(viewHost(id))).toEqual({ fichier: "f_2" });
    expect(conversation(id).view?.title).toBe("Bilan T4");

    await answerViewRequest({ action: "close", conversation: id });
    expect(conversation(id).view?.closed).toBe(true);
    setViewOpen(id, true);
    expect(conversation(id).view?.closed).toBe(false);
    // Un nouvel envoi de l’agent la rouvre.
    setViewOpen(id, false);
    await answerViewRequest({ action: "open", conversation: id, view: "presentations/apercu", title: "Aperçu" });
    expect(conversation(id).view?.closed).toBeUndefined();
  });

  it("refuse une conversation inconnue", async () => {
    await expect(
      answerViewRequest({ action: "open", conversation: "inconnue", view: "presentations/apercu", title: "Aperçu" }),
    ).rejects.toThrow("Conversation introuvable");
  });

  it("envoie à l’agent, au nom de l’utilisateur, le message d’une action de la vue, marqué", async () => {
    const id = start("presentations");
    await answerViewRequest({ action: "open", conversation: id, view: "presentations/apercu", title: "Aperçu" });
    await sendFromView(
      {
        kind: "panel",
        module: "presentations",
        reference: "presentations/apercu",
        host: viewHost(id),
        conversation: id,
      },
      "Refais la diapositive 3",
    );
    const turn = conversation(id).turns.at(-1)!;
    expect(turn.user.text).toBe("Refais la diapositive 3");
    expect(turn.user.contexts[0]?.title).toContain("Aperçu");
  });
});

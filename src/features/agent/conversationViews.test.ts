import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppInfo, Snapshot } from "../../lib/types";
import { selectionOf } from "../../shell/frameBridge";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import {
  answerViewRequest,
  closeViewTab,
  followViewLink,
  MAX_VIEWS,
  openFileTab,
  selectViewTab,
  sendFromView,
  setViewOpen,
  shownView,
  toggleAgentProfile,
  useAgentDetailTabs,
  useAgentProfileOpen,
  useShownFile,
  viewHost,
} from "./conversationViews";
import { createSession, type HarnessSession, type SessionOptions } from "./harness";
import { viewHref } from "./lib/viewLinks";
import { DETAILS_TAB, validateConversation, validateHeaders } from "./model";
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

vi.mock("../../shell/notifications", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../shell/notifications")>()),
  notify: vi.fn(),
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

describe("« Arrêter » (AP-80)", () => {
  it("coupe la réponse, la voix d’un fil, et tout ce que la conversation a confié", async () => {
    const id = start();
    useAgents.getState().update(id, { thread: true });
    void useAgents.getState().send(id, { text: "Lis mes mails", attachments: [], contexts: [] });
    await vi.waitFor(() => expect(conversation(id).turns.at(-1)?.status).toBe("running"));
    await useAgents.getState().stop(id);
    expect(conversation(id).turns.at(-1)?.status).toBe("cancelled");
    expect(commands).toContainEqual(["agents.tasks.stop", { coordinator: id }]);
    expect(commands.some(([command]) => command === "voice.hush")).toBe(true);
  });

  it("arrêter un worker ne coupe pas la voix d’Alfred ; un refus se dit, la réponse coupée quand même", async () => {
    const id = start();
    void useAgents.getState().send(id, { text: "Lis mes mails", attachments: [], contexts: [] });
    await vi.waitFor(() => expect(conversation(id).turns.at(-1)?.status).toBe("running"));
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      commands.push([command, args]);
      if (command === "agents.tasks.stop") throw new Error("Base indisponible");
      return null;
    });
    await expect(useAgents.getState().stop(id)).rejects.toThrow("Base indisponible");
    expect(conversation(id).turns.at(-1)?.status).toBe("cancelled");
    expect(commands.some(([command]) => command === "voice.hush")).toBe(false);
  });
});

describe("lien de vue dans un message", () => {
  const follow = (id: string, title: string, target: string) => followViewLink(id, viewHref(title, target));

  it("ouvre l’onglet de l’élément, le rouvre une fois fermé, et affiche le panneau", async () => {
    const id = start("presentations");
    await useAgents.getState().open(id);
    await follow(id, "Bilan T4", 'vue:presentations/apercu#bilan {"fichier":"f_1"}');
    expect(conversation(id).views).toMatchObject([
      { key: "bilan", view: "presentations/apercu", title: "Bilan T4", data: { fichier: "f_1" } },
    ]);
    expect(selectionOf(viewHost(id, "bilan"))).toEqual({ fichier: "f_1" });
    closeViewTab(id, "bilan");
    expect(conversation(id).views).toBeUndefined();
    await follow(id, "Bilan T4", 'vue:presentations/apercu#bilan {"fichier":"f_1"}');
    expect(shownView(conversation(id))?.key).toBe("bilan");
    setViewOpen(id, false);
    await follow(id, "le bilan", "vue:presentations/apercu#bilan");
    // Sans données : l’onglet ouvert garde les siennes, et son titre.
    expect(conversation(id).views).toMatchObject([{ key: "bilan", title: "Bilan T4", data: { fichier: "f_1" } }]);
    expect(conversation(id).viewsHidden).toBeUndefined();
  });

  it("sans clé, reprend l’onglet qui montre ces données, sinon ouvre un onglet par élément", async () => {
    const id = start("presentations");
    await answerViewRequest({
      action: "open",
      conversation: id,
      view: "presentations/apercu",
      title: "Bilan",
      key: "bilan",
      data: { fichier: "f_1" },
    });
    await follow(id, "Devis", 'vue:presentations/apercu {"fichier":"f_2"}');
    await follow(id, "Plan", 'vue:presentations/apercu {"fichier":"f_3"}');
    await follow(id, "Bilan", 'vue:presentations/apercu {"fichier":"f_1"}');
    expect(conversation(id).views?.map((view) => view.title)).toEqual(["Bilan", "Devis", "Plan"]);
    expect(shownView(conversation(id))?.key).toBe("bilan");
  });

  it("depuis une page, affiche la conversation dans la page Agent, où se trouve le panneau", async () => {
    const id = start();
    useShell.setState({ view: { kind: "page", reference: "notes/liste" } as never });
    await follow(id, "Bilan", 'vue:presentations/apercu {"fichier":"f_1"}');
    expect(useShell.getState().view.kind).toBe("agent");
    expect(useAgents.getState().activeId).toBe(id);
  });

  it("refuse la vue d’un autre module et un lien illisible, et le dit", async () => {
    const id = start("presentations");
    await follow(id, "Devis", "vue:devis/fiche");
    await follow(id, "Bilan", 'vue:presentations/apercu {"fichier":}');
    expect(conversation(id).views).toBeUndefined();
    const shown = JSON.stringify(vi.mocked(notify).mock.calls);
    expect(shown).toContain("liée à un autre module");
    expect(shown).toContain("mal écrit");
  });
});

describe("vue de conversation", () => {
  const open = (id: string, title: string, data?: unknown, key?: string) =>
    answerViewRequest({
      action: "open",
      conversation: id,
      view: "presentations/apercu",
      title,
      ...(data === undefined ? {} : { data }),
      ...(key ? { key } : {}),
    });

  it("s’ouvre avec ses données dans son onglet, se met à jour par sa clé, enregistrée avec la conversation", async () => {
    const id = start("presentations");
    await open(id, "Aperçu", { fichier: "f_1" });
    // Sans clé, la clé est la vue.
    expect(conversation(id).views).toMatchObject([
      { key: "presentations/apercu", view: "presentations/apercu", title: "Aperçu", data: { fichier: "f_1" } },
    ]);
    expect(conversation(id).tab).toBe("presentations/apercu");
    expect(selectionOf(viewHost(id, "presentations/apercu"))).toEqual({ fichier: "f_1" });

    await open(id, "Bilan T4", { fichier: "f_2" });
    expect(conversation(id).views).toHaveLength(1);
    expect(conversation(id).views?.[0]?.title).toBe("Bilan T4");
    expect(selectionOf(viewHost(id, "presentations/apercu"))).toEqual({ fichier: "f_2" });
  });

  it("ouvre un onglet par élément, dans l’ordre, et rend actif celui que l’agent envoie", async () => {
    const id = start("presentations");
    await open(id, "Bilan", { fichier: "f_1" }, "bilan");
    await open(id, "Devis 12", { fichier: "f_2" }, "devis-12");
    expect(conversation(id).views?.map((view) => view.key)).toEqual(["bilan", "devis-12"]);
    expect(shownView(conversation(id))?.key).toBe("devis-12");
    expect(selectionOf(viewHost(id, "bilan"))).toEqual({ fichier: "f_1" });

    // L’utilisateur passe sur « Suivi » : son choix est gardé avec la conversation.
    selectViewTab(id, DETAILS_TAB);
    expect(conversation(id).tab).toBe(DETAILS_TAB);
    expect(shownView(conversation(id))).toBeUndefined();
    selectViewTab(id, "bilan");
    expect(shownView(conversation(id))?.key).toBe("bilan");
    // Une mise à jour par l’agent remet son onglet devant, à sa place.
    selectViewTab(id, DETAILS_TAB);
    await open(id, "Devis 12 (v2)", { fichier: "f_3" }, "devis-12");
    expect(conversation(id).views?.map((view) => view.key)).toEqual(["bilan", "devis-12"]);
    expect(conversation(id).tab).toBe("devis-12");
  });

  it("ferme un onglet par l’utilisateur ou par l’agent, et les retire tous sans clé", async () => {
    const id = start("presentations");
    await open(id, "Bilan", {}, "bilan");
    await open(id, "Devis", {}, "devis");
    closeViewTab(id, "devis");
    expect(conversation(id).views?.map((view) => view.key)).toEqual(["bilan"]);
    // L’onglet affiché est parti : le panneau revient au dernier élément, ou à « Suivi » sans élément.
    expect(shownView(conversation(id))?.key).toBe("bilan");
    await open(id, "Devis", {}, "devis");
    await answerViewRequest({ action: "close", conversation: id, key: "bilan" });
    expect(conversation(id).views?.map((view) => view.key)).toEqual(["devis"]);
    await answerViewRequest({ action: "close", conversation: id });
    expect(conversation(id).views).toBeUndefined();
    expect(shownView(conversation(id))).toBeUndefined();
  });

  it("garde au plus ses onglets : le plus ancien part", async () => {
    const id = start("presentations");
    for (let index = 0; index <= MAX_VIEWS; index += 1) await open(id, `Élément ${index}`, {}, `e${index}`);
    expect(conversation(id).views).toHaveLength(MAX_VIEWS);
    expect(conversation(id).views?.[0]?.key).toBe("e1");
  });

  it("se ferme et se rouvre ; un nouvel envoi de l’agent rouvre le panneau", async () => {
    const id = start("presentations");
    await open(id, "Aperçu");
    setViewOpen(id, false);
    expect(conversation(id).viewsHidden).toBe(true);
    setViewOpen(id, true);
    expect(conversation(id).viewsHidden).toBeUndefined();
    setViewOpen(id, false);
    await open(id, "Aperçu");
    expect(conversation(id).viewsHidden).toBeUndefined();
  });

  it("convertit une conversation enregistrée avec une seule vue", () => {
    const saved = {
      ...conversation(start()),
      view: { view: "presentations/apercu", title: "Aperçu", data: { fichier: "f" }, at: 5, closed: true },
    };
    const item = {
      key: "presentations/apercu",
      view: "presentations/apercu",
      title: "Aperçu",
      data: { fichier: "f" },
      at: 5,
    };
    const read = validateConversation(saved);
    expect(read.views).toEqual([item]);
    expect(read.tab).toBe("presentations/apercu");
    expect(read.viewsHidden).toBe(true);
    expect("view" in read).toBe(false);
    const { turns: _turns, ...header } = saved;
    expect(validateHeaders([header])[0]?.views).toEqual([item]);
  });

  it("ne met des onglets en tête du panneau qu’avec un élément : « Suivi » d’abord, puis les éléments", async () => {
    const id = start("presentations");
    await act(() => useAgents.getState().open(id));
    const { result } = renderHook(() => useAgentDetailTabs());
    expect(result.current).toBeUndefined();
    await act(() => open(id, "Bilan", {}, "bilan"));
    expect(result.current?.tabs).toEqual([
      { id: DETAILS_TAB, label: "Suivi" },
      { id: "bilan", label: "Bilan", closable: true },
    ]);
    expect(result.current?.selectedTab).toBe("bilan");
    act(() => result.current?.onTabChange(DETAILS_TAB));
    expect(result.current?.selectedTab).toBe(DETAILS_TAB);
    act(() => result.current?.onTabClose("bilan"));
    expect(result.current).toBeUndefined();
  });

  it("met deux éléments d’une même vue au même niveau que « Suivi », sous leur propre titre", async () => {
    const id = start("atls");
    await act(() => useAgents.getState().open(id));
    const show = (key: string, title: string) =>
      answerViewRequest({ action: "open", conversation: id, key, view: "atls/apercu", title, data: { id: key } });
    const { result } = renderHook(() => useAgentDetailTabs());
    await act(() => show("page:1", "Architecture du portail"));
    await act(() => show("jira:PORTAIL-40", "PORTAIL-40"));
    expect(result.current?.tabs.map((tab) => tab.label)).toEqual(["Suivi", "Architecture du portail", "PORTAIL-40"]);
    expect(result.current?.selectedTab).toBe("jira:PORTAIL-40");
  });

  it("ouvre un fichier de l’agent dans son onglet, une fois, et la fiche par le bouton à côté du nom", async () => {
    const id = start();
    await act(() => useAgents.getState().open(id));
    const { result } = renderHook(() => ({
      tabs: useAgentDetailTabs()?.tabs.map((tab) => tab.label),
      file: useShownFile(id),
      profile: useAgentProfileOpen(),
    }));
    act(() => void expect(openFileTab(id, "sorties/Devis Vega.pdf")).toBe(true));
    act(() => void openFileTab(id, "sorties/Devis Vega.pdf"));
    expect(result.current).toEqual({
      tabs: ["Suivi", "Devis Vega.pdf"],
      file: "sorties/Devis Vega.pdf",
      profile: false,
    });
    act(() => toggleAgentProfile());
    expect(result.current).toEqual({ tabs: ["Suivi", "Devis Vega.pdf", "Fiche"], file: undefined, profile: true });
    // Un module qui ferme ses vues ne ferme pas ce que l’utilisateur a ouvert.
    await act(() => answerViewRequest({ action: "close", conversation: id }));
    expect(result.current.tabs).toEqual(["Suivi", "Devis Vega.pdf", "Fiche"]);
    act(() => toggleAgentProfile());
    expect(result.current).toMatchObject({ tabs: ["Suivi", "Devis Vega.pdf"], profile: false });
  });

  it("panneau fermé : la fiche et un fichier le rouvrent ; ailleurs que sur la page Agent, le fichier reste sur place", async () => {
    const id = start();
    await act(() => useAgents.getState().open(id));
    openFileTab(id, "a.pdf");
    setViewOpen(id, false);
    toggleAgentProfile();
    expect(conversation(id).viewsHidden).toBeUndefined();
    expect(shownView(conversation(id))?.key).toBe("alfred:profile");
    useShell.setState({ view: { kind: "activity" } });
    expect(openFileTab(id, "b.pdf")).toBe(false);
    useShell.setState({ view: { kind: "agent" } });
    expect(openFileTab("autre", "b.pdf")).toBe(false);
  });

  it("refuse une conversation inconnue", async () => {
    await expect(
      answerViewRequest({ action: "open", conversation: "inconnue", view: "presentations/apercu", title: "Aperçu" }),
    ).rejects.toThrow("Conversation introuvable");
  });

  it("envoie à l’agent, au nom de l’utilisateur, le message d’une action de la vue, marqué", async () => {
    const id = start("presentations");
    await answerViewRequest({ action: "open", conversation: id, view: "presentations/apercu", title: "Aperçu" });
    await answerViewRequest({
      action: "open",
      conversation: id,
      view: "presentations/apercu",
      title: "Devis",
      key: "d",
    });
    await sendFromView(
      {
        kind: "panel",
        module: "presentations",
        reference: "presentations/apercu",
        host: viewHost(id, "presentations/apercu"),
        conversation: id,
      },
      "Refais la diapositive 3",
    );
    const turn = conversation(id).turns.at(-1)!;
    expect(turn.user.text).toBe("Refais la diapositive 3");
    expect(turn.user.contexts[0]?.title).toContain("Aperçu");
  });
});

import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ActionBar } from "socle-ui";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentPageDecl, ResolvedPage, Snapshot } from "../../lib/types";
import { useAgentPageBars } from "../../shell/agentPageBar";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useComposerDrafts } from "./drafts";
import { createSession, type HarnessSession, listModels, type SessionOptions, useHarnesses } from "./harness";
import { ModuleAgentDetail, ModuleAgentPage as Page } from "./ModuleAgentPage";
import type { Conversation } from "./model";
import { pageChoiceKey, usePageChoices } from "./pageChoices";
import { useAgentPreferences } from "./panel/agentPreferences";
import { render } from "./socle.test-helper";
import { resetAgentEngine, useAgents } from "./store";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: vi.fn(() => () => undefined),
}));
vi.mock("./harness", async (original) => ({
  ...(await original<typeof import("./harness")>()),
  createSession: vi.fn(),
  listModels: vi.fn(async () => []),
}));

const REFERENCE = "fichiers/questions";
/** La page et sa part de la barre du haut, que la coquille dessine (`useSectionFrame`). */
function ModuleAgentPage({ page, shown }: { page: ResolvedPage; shown: boolean }) {
  const bar = useAgentPageBars((state) => state.bars[page.reference]);
  return (
    <>
      <header>
        <h1>{bar?.title}</h1>
        <ActionBar zone="topbar" subject="la conversation" actions={bar?.actions ?? []} />
      </header>
      <Page page={page} shown={shown} />
    </>
  );
}

const never = () => new Promise<never>(() => undefined);

function agentPage(agent: Partial<AgentPageDecl> = {}): ResolvedPage {
  return {
    reference: REFERENCE,
    module: "fichiers",
    id: "questions",
    title: "Questions",
    icon: null,
    description: "Vos documents répondent.",
    hidden: false,
    readOnly: false,
    missing: false,
    errors: [],
    uses: { clients: [], functions: [] },
    panel: null,
    agent: { instruction: "Réponds.", functions: ["chercher"], ...agent },
  } as ResolvedPage;
}

function stored(id: string, at: number, patch: Partial<Conversation> = {}): Conversation {
  return {
    id,
    title: `Conversation ${id}`,
    provider: "claude",
    cwd: "/docs",
    autonomy: "strict",
    createdAt: at,
    updatedAt: at,
    archived: false,
    unread: false,
    started: true,
    origin: { reference: REFERENCE, title: "Questions", agent: true, cwd: "/docs" },
    turns: [
      {
        id: `${id}-t1`,
        user: { text: `Question ${id}`, attachments: [], contexts: [] },
        items: [],
        status: "done",
        startedAt: at,
        endedAt: at,
      },
    ],
    ...patch,
  };
}

let answers: Record<string, (args: Record<string, unknown>) => unknown>;
let database: Conversation[];
let settings: Record<string, unknown>;
let opened: SessionOptions[];
const realLoad = useAgents.getState().load;
const called = (command: string) =>
  native.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
const installed = (...providers: string[]) =>
  useHarnesses.setState({
    probes: Object.fromEntries(
      ["claude", "codex", "opencode"].map((provider) => [
        provider,
        { status: "ready", value: { installed: providers.includes(provider) } },
      ]),
    ) as never,
  });
const current = () => {
  const { loaded } = useAgents.getState();
  return loaded[useShell.getState().pageConversation[REFERENCE] ?? ""];
};

beforeEach(() => {
  database = [];
  settings = {};
  opened = [];
  localStorage.clear();
  answers = {
    "conversations.list": () => database.map(({ turns: _turns, ...header }) => header),
    "conversations.get": (args) => structuredClone(database.find((item) => item.id === args.id) ?? null),
    "settings.get": (args) => settings[args.key as string] ?? null,
    // Lecture groupée : chaque clé passe par la réponse de `settings.get` du test (muette, en échec ou non).
    "settings.getMany": async (args) =>
      Object.fromEntries(
        await Promise.all(
          (args.keys as string[]).map(async (key) => [key, await answers["settings.get"]({ key })] as const),
        ),
      ),
    "settings.set": (args) => {
      settings[args.key as string] = args.value;
      return null;
    },
    "agentPages.prepare": () => ({ cwd: "/docs", autonomy: "strict", problem: null }),
    "agentPages.authorize": () => ({ cwd: "/docs", autonomy: "strict", instructions: "Consigne de la page" }),
    "space.turnStart": () => ({ tree: "t" }),
    "agentWorkspace.gitSummary": () => ({ root: "/docs", files: [], additions: 0, deletions: 0, truncated: false }),
  };
  native.invoke.mockReset();
  native.invoke.mockImplementation(
    async (command: string, args: Record<string, unknown> = {}) => (await answers[command]?.(args)) ?? null,
  );
  vi.mocked(listModels).mockImplementation(async () => []);
  vi.mocked(createSession).mockReset();
  vi.mocked(createSession).mockImplementation(async (options) => {
    opened.push(options);
    return {
      send: vi.fn(async () => undefined),
      steer: vi.fn(),
      answer: vi.fn(),
      stopTask: vi.fn(),
      cancel: vi.fn(async () => undefined),
      close: vi.fn(async () => undefined),
    } as unknown as HarnessSession;
  });
  useNotifications.setState({ items: [], toasts: [] });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    view: { kind: "section", id: "fichiers/principal" },
    activeTab: { "fichiers/principal": REFERENCE },
    pageConversation: {},
  });
  resetAgentEngine();
  useComposerDrafts.setState({ drafts: {}, ready: true });
  useAgents.setState({
    loaded: {},
    headers: [],
    runtime: {},
    activeId: null,
    ready: false,
    loadError: undefined,
    load: realLoad,
  });
  usePageChoices.setState({ values: {} });
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: null, textEditor: null },
    status: "idle",
  });
  installed("claude", "codex");
});

const composer = () => screen.findByRole("textbox", { name: /^Message à/ });
async function ask(text: string) {
  await userEvent.type(await composer(), `${text}{Enter}`);
  await waitFor(() => expect(opened.length).toBeGreaterThan(0));
}

describe("page agent d’un module", () => {
  it("s’affiche et laisse écrire même si ni les harnais, ni les modèles, ni le dossier, ni les réglages ne répondent", async () => {
    vi.mocked(listModels).mockImplementation(never);
    useHarnesses.setState({ probes: {} });
    answers["agentPages.prepare"] = never;
    answers["settings.get"] = (args) => (String(args.key).startsWith("agents.page") ? never() : null);
    answers["agentWorkspace.gitSummary"] = never;
    render(<ModuleAgentPage page={agentPage({ suggestions: ["Quel est le plan ?"] })} shown />);
    expect(await screen.findByRole("button", { name: "Quel est le plan ?" })).toBeEnabled();
    const field = await composer();
    await userEvent.type(field, "Bonjour");
    expect(field).toHaveTextContent("Bonjour");
  });

  it("montre son cadre pendant que la liste des conversations ne répond jamais", async () => {
    answers["conversations.list"] = never;
    render(<ModuleAgentPage page={agentPage()} shown />);
    expect(await screen.findByRole("status", { name: "Chargement des conversations…" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Nouvelle conversation" })).toBeInTheDocument();
  });

  it("ouvre une session seulement après l’accord du cœur, avec la consigne de la page et sans l’espace", async () => {
    let grant: (value: unknown) => void = () => undefined;
    answers["agentPages.authorize"] = () => new Promise((resolve) => (grant = resolve));
    render(<ModuleAgentPage page={agentPage()} shown />);
    await userEvent.type(await composer(), "Où est le contrat ?{Enter}");
    await waitFor(() => expect(called("agentPages.authorize")).toHaveLength(1));
    expect(createSession).not.toHaveBeenCalled();
    grant({ cwd: "/docs", autonomy: "strict", instructions: "Consigne de la page" });
    await waitFor(() => expect(opened).toHaveLength(1));
    expect(opened[0]).toMatchObject({ cwd: "/docs", autonomy: "strict", spaceDir: undefined });
    expect(opened[0].instructions).toContain("Consigne de la page");
    expect(opened[0].instructions).not.toContain("Tu mets en place pages");
    expect(called("agentPages.authorize")[0]).toEqual({ reference: REFERENCE, conversation: current().id });
  });

  it("n’ouvre rien si l’accord est refusé, et garde le message pour le relancer", async () => {
    answers["agentPages.authorize"] = () => Promise.reject(new Error("Accès refusé"));
    render(<ModuleAgentPage page={agentPage()} shown />);
    await userEvent.type(await composer(), "Où ?{Enter}");
    await waitFor(() => expect(current().turns.at(-1)).toMatchObject({ status: "error", error: "Accès refusé" }));
    expect(createSession).not.toHaveBeenCalled();
    expect(current().turns[0].user.text).toBe("Où ?");
  });

  it("« Arrêter » pendant la demande d’accord : la session ne s’ouvre pas après coup", async () => {
    let grant: (value: unknown) => void = () => undefined;
    answers["agentPages.authorize"] = () => new Promise((resolve) => (grant = resolve));
    render(<ModuleAgentPage page={agentPage()} shown />);
    await userEvent.type(await composer(), "Où ?{Enter}");
    await waitFor(() => expect(called("agentPages.authorize")).toHaveLength(1));
    await act(() => useAgents.getState().cancel(current().id));
    grant({ cwd: "/docs", instructions: "x" });
    await waitFor(() => expect(current().turns.at(-1)?.status).toBe("cancelled"));
    expect(createSession).not.toHaveBeenCalled();
  });

  it("garde le choix de modèle de l’utilisateur pour les conversations suivantes de cette page", async () => {
    vi.mocked(listModels).mockImplementation(async (provider) =>
      provider === "codex" ? [{ id: "gpt-6", name: "GPT-6", efforts: [] }] : [],
    );
    render(<ModuleAgentPage page={agentPage()} shown />);
    await userEvent.click(await screen.findByRole("button", { name: /modèle de l’agent$/ }));
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "GPT-6" }));
    expect(settings[pageChoiceKey(REFERENCE)]).toEqual({ provider: "codex", model: "gpt-6" });
    await ask("Première");
    expect(opened[0]).toMatchObject({ provider: "codex", model: "gpt-6" });
    // Le choix du harnais ne change pas ce que le cœur autorise.
    expect(called("agentPages.authorize")[0]).toEqual({ reference: REFERENCE, conversation: current().id });
    await userEvent.click(screen.getByRole("button", { name: "Nouvelle conversation" }));
    await waitFor(() => expect(current().started).toBe(false));
    expect(current()).toMatchObject({ provider: "codex", model: "gpt-6", autonomy: "strict" });
  });

  it("prend le choix gardé, sinon celui du module, sinon « Dans les pages »", async () => {
    settings["agents.pageModel"] = { provider: "codex", model: "gpt-pages" };
    const { unmount } = render(<ModuleAgentPage page={agentPage()} shown />);
    await waitFor(() => expect(current()).toMatchObject({ provider: "codex", model: "gpt-pages" }));
    unmount();
    const declared = render(
      <ModuleAgentPage page={agentPage({ provider: "claude", model: "opus", effort: "high" })} shown />,
    );
    await waitFor(() => expect(current()).toMatchObject({ provider: "claude", model: "opus", effort: "high" }));
    declared.unmount();
    usePageChoices.setState({ values: {} });
    settings[pageChoiceKey(REFERENCE)] = { provider: "codex", model: "gpt-choisi" };
    render(<ModuleAgentPage page={agentPage({ provider: "claude" })} shown />);
    await waitFor(() => expect(current()).toMatchObject({ provider: "codex", model: "gpt-choisi" }));
  });

  it("remplace un harnais absent et l’explique", async () => {
    installed("claude");
    render(<ModuleAgentPage page={agentPage({ provider: "opencode" })} shown />);
    expect(
      await screen.findByText(/OpenCode, prévu par la page, n’est pas installé : Claude Code le remplace/),
    ).toBeInTheDocument();
    expect(current().provider).toBe("claude");
  });

  it("reprend la dernière conversation de la page et propose de continuer sans le harnais disparu", async () => {
    installed("claude");
    database = [
      stored("vieille", 1_000),
      stored("recente", 3_000, { provider: "codex" }),
      stored("autre", 9_000, { origin: undefined }),
    ];
    render(<ModuleAgentPage page={agentPage()} shown />);
    expect(await screen.findByText("Question recente")).toBeInTheDocument();
    await userEvent.click(await screen.findByRole("button", { name: "Continuer avec Claude Code" }));
    expect(current()).toMatchObject({ id: "recente", provider: "claude" });
  });

  it("montre ses conversations précédentes, et elles seules, dans le panneau de droite", async () => {
    database = [stored("vieille", 1_000), stored("recente", 3_000), stored("autre", 9_000, { origin: undefined })];
    render(
      <>
        <ModuleAgentPage page={agentPage()} shown />
        <aside>
          <ModuleAgentDetail page={agentPage()} />
        </aside>
      </>,
    );
    const row = await screen.findByRole("row", { name: /Conversation vieille/ });
    expect(screen.queryByText("Conversation autre")).toBeNull();
    await userEvent.click(row);
    expect(await screen.findByText("Question vieille")).toBeInTheDocument();
    // La page Agent garde sa propre conversation.
    expect(useAgents.getState().activeId).toBeNull();
  });

  it("une reprise depuis la page reste dans la page et repasse par l’accord", async () => {
    database = [stored("recente", 3_000)];
    render(<ModuleAgentPage page={agentPage()} shown />);
    await screen.findByText("Question recente");
    await act(() =>
      useAgents
        .getState()
        .fork("recente", "recente-t1")
        .then(() => undefined),
    );
    expect(current().id).not.toBe("recente");
    await ask("Suite");
    expect(called("agentPages.authorize")).toEqual([{ reference: REFERENCE, conversation: current().id }]);
  });

  it("un dossier choisi par l’utilisateur reste le sien, et le périmètre reste celui de la page", async () => {
    render(<ModuleAgentPage page={agentPage()} shown />);
    await waitFor(() => expect(current()?.cwd).toBe("/docs"));
    act(() => useAgents.getState().update(current().id, { cwd: "/ailleurs" }));
    await ask("Où ?");
    expect(opened[0].cwd).toBe("/ailleurs");
    expect(called("agentPages.authorize")[0]).toEqual({ reference: REFERENCE, conversation: current().id });
  });

  it("dit qu’un dossier n’est pas accordé, sans bloquer la lecture", async () => {
    answers["agentPages.prepare"] = () => ({
      cwd: "",
      autonomy: "strict",
      problem: "Le dossier « docs » n’est pas accordé.",
    });
    database = [stored("recente", 3_000)];
    render(<ModuleAgentPage page={agentPage({ folder: { id: "docs" } })} shown />);
    expect(await screen.findByText(/Le dossier « docs » n’est pas accordé/)).toBeInTheDocument();
    expect(await screen.findByText("Question recente")).toBeInTheDocument();
  });

  it("met le nom et les actions de sa conversation dans la barre du haut, sans second en-tête ; F2 renomme", async () => {
    database = [stored("recente", 3_000)];
    const { rerender } = render(<ModuleAgentPage page={agentPage()} shown />);
    expect(await screen.findByRole("heading", { name: "Conversation recente" })).toBeInTheDocument();
    const inside = within(screen.getByRole("region", { name: "Questions" }));
    expect(inside.queryByText("Conversation recente")).toBeNull();
    expect(inside.queryByRole("button", { name: "Nouvelle conversation" })).toBeNull();
    fireEvent.keyDown(window, { key: "F2" });
    const input = await screen.findByRole("textbox", { name: /Nom de la conversation/ });
    await userEvent.clear(input);
    await userEvent.type(input, "Contrats{Enter}");
    await waitFor(() => expect(useAgentPageBars.getState().bars[REFERENCE]?.title).toBe("Contrats"));
    // Masquée, elle rend la barre.
    rerender(<ModuleAgentPage page={agentPage()} shown={false} />);
    expect(useAgentPageBars.getState().bars[REFERENCE]).toBeUndefined();
  });

  it("masquée, elle rend la saisie à la page affichée", async () => {
    const { rerender } = render(<ModuleAgentPage page={agentPage()} shown />);
    await composer();
    rerender(<ModuleAgentPage page={agentPage()} shown={false} />);
    expect(screen.queryByRole("textbox", { name: /^Message à/ })).toBeNull();
  });

  it("gros volume : 2 000 conversations d’espace, la page reste rapide", async () => {
    database = Array.from({ length: 2_000 }, (_, index) =>
      stored(`c${index}`, index + 1, index % 4 ? { origin: undefined } : {}),
    );
    const started = performance.now();
    render(
      <>
        <ModuleAgentPage page={agentPage()} shown />
        <ModuleAgentDetail page={agentPage()} />
      </>,
    );
    await screen.findByText("Question c1996");
    const elapsed = performance.now() - started;
    console.info(`page agent, 2 000 conversations : ${Math.round(elapsed)} ms`);
    expect(elapsed).toBeLessThan(3_000);
    const list = performance.now();
    expect((await screen.findAllByRole("row")).length).toBe(100);
    expect(screen.getByText("100 dernières conversations sur 500")).toBeInTheDocument();
    console.info(`lignes montées : ${screen.getAllByRole("row").length}, ${Math.round(performance.now() - list)} ms`);
    // Une seule conversation est lue en entier.
    expect(called("conversations.get")).toHaveLength(1);
  });
});

import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { hoverRow } from "../../../tests/support/rows";
import type { Snapshot } from "../../lib/types";
import { useAgentPageBars } from "../../shell/agentPageBar";
import type { AgentSlot } from "../../shell/agentSlots";
import type { FrameIdentity } from "../../shell/frameBridge";
import { useShell } from "../../shell/store";
import { AgentPage } from "./AgentPage";
import {
  AgentSlotView,
  createPageConversation,
  listPageConversations,
  openPageConversation,
  startLike,
} from "./agentSlot";
import { useComposerDrafts } from "./drafts";
import { useHarnesses } from "./harness";
import type { Conversation } from "./model";
import { usePageChoices } from "./pageChoices";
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
  listModels: vi.fn(async () => []),
}));

const identity: FrameIdentity = { kind: "page", module: "docs", reference: "docs/accueil" };
const slotOf = (conversation: string, patch: Partial<AgentSlot> = {}): AgentSlot => ({
  slot: "e1",
  kind: "conversation",
  conversation,
  fill: false,
  canCreate: false,
  ...patch,
});

function stored(id: string, patch: Partial<Conversation> = {}): Conversation {
  return {
    id,
    title: `Titre ${id}`,
    provider: "claude",
    model: "sonnet",
    effort: "high",
    cwd: "/docs",
    autonomy: "strict",
    createdAt: 1_000,
    updatedAt: 1_000,
    archived: false,
    unread: false,
    started: true,
    origin: { reference: "docs/accueil", title: "Accueil", agent: true, cwd: "/docs" },
    plan: [{ text: "Chercher", status: "completed" }],
    turns: [
      {
        id: `${id}-t1`,
        user: {
          text: `Question ${id}`,
          attachments: [{ path: "/docs/a.pdf", name: "a.pdf" }],
          contexts: [{ id: "p", title: "Texte collé 1", text: "long" }],
        },
        items: [
          {
            kind: "activity",
            id: "a1",
            activityKind: "command",
            title: "alfred call",
            detail: "alfred call docs/chercher",
            status: "completed",
          },
          { kind: "message", id: "m1", content: "Voir [contrat](/docs/contrat.md).\n\n```ts\nconst a = 1;\n```" },
        ],
        status: "done",
        startedAt: 1_000,
        endedAt: 4_000,
      },
    ],
    ...patch,
  } as Conversation;
}

let database: Conversation[];
let own: string[];
let answers: Record<string, (args: Record<string, unknown>) => unknown>;
const realLoad = useAgents.getState().load;

beforeEach(() => {
  database = [stored("c1"), stored("autre", { origin: { reference: "docs/accueil", title: "x", agent: true } })];
  own = ["c1"];
  answers = {
    "conversations.list": () => database.map(({ turns: _turns, ...header }) => header),
    "conversations.get": (args) => structuredClone(database.find((item) => item.id === args.id) ?? null),
    "frame.agents.mine": () => own,
    "frame.agents.define": () => ({ autonomy: "strict" }),
    "agentPages.prepare": () => ({ cwd: "/docs", autonomy: "strict", problem: null }),
  };
  native.invoke.mockReset();
  native.invoke.mockImplementation(
    async (command: string, args: Record<string, unknown> = {}) => (await answers[command]?.(args)) ?? null,
  );
  useShell.setState({
    snapshot: { path: "/espace", name: "E", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    view: { kind: "agent" },
    pageConversation: {},
    embedded: {},
    forked: null,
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
  useHarnesses.setState({
    probes: Object.fromEntries(
      ["claude", "codex", "opencode"].map((p) => [p, { status: "ready", value: { installed: p !== "opencode" } }]),
    ) as never,
  });
});

const view = (slot: AgentSlot, shown = true) => (
  <AgentSlotView identity={identity} slot={slot} shown={shown} onAction={() => undefined} />
);

/** Ce que l’utilisateur peut lire et faire dans une conversation : rôles, noms et textes, sans les identifiants. */
function surface(root: HTMLElement) {
  const transcript = root.querySelector("[data-transcript]") as HTMLElement;
  const controls = (from: HTMLElement) =>
    within(from)
      .queryAllByRole("button", { hidden: true })
      .map((button) => button.getAttribute("aria-label") ?? button.textContent?.trim());
  return {
    html: transcript.innerHTML.replace(/(id|for|aria-(?:labelledby|controls|describedby))="[^"]*"/g, ""),
    transcript: controls(transcript),
    options: within(root)
      .getAllByRole("button", { hidden: true })
      .map((b) => b.getAttribute("aria-label"))
      .filter(
        (l) =>
          l && /modèle de l’agent|effort|Autonomie|dossier de travail|Ajouter au message|voix|Dicter|Envoyer/.test(l),
      ),
    field: within(root)
      .getByRole("textbox", { name: /^Message à/ })
      .getAttribute("aria-label"),
  };
}

/** La liste des modèles, vide ici, arrive après l’affichage : « Sonnet » devient « sonnet ». La comparaison l’attend. */
const modelsRead = (root: HTMLElement) =>
  waitFor(() => expect(surface(root).options).toContain("sonnet : modèle de l’agent"));

describe("conversation placée dans une page", () => {
  it("parité : même relevé, mêmes actions au survol, même saisie que la page Agent", async () => {
    const page = render(<AgentPage />);
    await act(() => useAgents.getState().open("c1"));
    await screen.findByText("Question c1");
    await waitFor(() =>
      expect(within(page.container).getByRole("textbox", { name: /^Message à/ })).toBeInTheDocument(),
    );
    await modelsRead(page.container);
    const reference = surface(page.container);
    page.unmount();
    for (const fill of [true, false]) {
      const placed = render(view(slotOf("c1", { fill })));
      await screen.findByText("Question c1");
      await waitFor(() =>
        expect(within(placed.container).getByRole("textbox", { name: /^Message à/ })).toBeInTheDocument(),
      );
      await modelsRead(placed.container);
      expect(surface(placed.container)).toEqual(reference);
      placed.unmount();
    }
    // La référence n’est pas vide : date, copie, citation et reprise y sont.
    expect(reference.transcript.join(" ")).toMatch(/Copier/);
    expect(reference.transcript.join(" ")).toMatch(/Repartir d.ici/);
    expect(reference.options.join(" ")).toMatch(/modèle de l’agent.*Autonomie.*dossier de travail/);
  });

  it("parité : l’accord demandé par l’agent est la même carte", async () => {
    const cards: string[] = [];
    for (const element of [<AgentPage key="a" />, view(slotOf("c1"))]) {
      const placed = render(element);
      await act(() => useAgents.getState().open("c1"));
      await screen.findByText("Question c1");
      act(() =>
        useAgents.setState({
          runtime: {
            c1: {
              status: "responding",
              approvals: [
                {
                  id: "x",
                  title: "Modifier un fichier",
                  detail: "a.txt",
                  options: [
                    { id: "allow", label: "Autoriser", kind: "allow" },
                    { id: "deny", label: "Refuser", kind: "deny" },
                  ],
                },
              ],
              questions: [],
              queued: [],
            },
          },
        }),
      );
      const card = await screen.findByRole("region", { name: /Modifier un fichier/ });
      cards.push(card.textContent ?? "");
      placed.unmount();
      useAgents.setState({ runtime: {} });
    }
    expect(cards[1]).toBe(cards[0]);
  });

  it("seule en pleine page : pas de bandeau à elle, son nom et ses actions vont dans la barre du haut", async () => {
    const placed = render(view(slotOf("c1", { fill: true, topbar: true })));
    await screen.findByText("Question c1");
    expect(within(placed.container).queryByRole("toolbar", { name: "la conversation" })).toBeNull();
    expect(within(placed.container).queryByRole("textbox", { name: "Nom de la conversation" })).toBeNull();
    const bar = useAgentPageBars.getState().bars["docs/accueil"];
    expect(bar?.title).toBe("Titre c1");
    expect(bar?.actions.map((action) => action.id)).toEqual(["new", "history", "open", "archive", "rename"]);
    placed.unmount();
    expect(useAgentPageBars.getState().bars["docs/accueil"]).toBeUndefined();

    // Sans la barre du haut (colonne, panneau, deux conversations), le bandeau reste dans la vue.
    const column = render(view(slotOf("c1", { fill: true })));
    await screen.findByText("Question c1");
    expect(within(column.container).getByRole("toolbar", { name: "la conversation" })).toBeInTheDocument();
    expect(useAgentPageBars.getState().bars["docs/accueil"]).toBeUndefined();
  });

  it("deux conversations en même temps, chacune avec sa saisie", async () => {
    database.push(stored("c2"));
    own = ["c1", "c2"];
    render(
      <>
        {view(slotOf("c1"))}
        {view(slotOf("c2"))}
      </>,
    );
    await screen.findByText("Question c1");
    await screen.findByText("Question c2");
    await userEvent.type(await screen.findByRole("textbox", { name: "Message à Titre c2" }), "Bonjour");
    expect(screen.getByRole("textbox", { name: "Message à Titre c1" })).not.toHaveTextContent("Bonjour");
    expect(useShell.getState().embedded).toEqual({ c1: 1, c2: 1 });
  });

  it("ne montre pas la conversation d’une autre page", async () => {
    render(view(slotOf("autre")));
    expect(await screen.findByText("Conversation introuvable")).toBeInTheDocument();
    expect(screen.queryByText("Question autre")).toBeNull();
    await expect(openPageConversation(identity, { id: "autre" })).rejects.toThrow("pas à cette page");
  });

  it("rien ne s’affiche de la conversation tant que le cœur ne l’a pas vérifiée, et la page reste là", async () => {
    answers["frame.agents.mine"] = () => new Promise(() => undefined);
    render(view(slotOf("c1")));
    await waitFor(() => expect(useAgents.getState().ready).toBe(true));
    expect(screen.queryByText("Question c1")).toBeNull();
    expect(await screen.findByRole("status", { name: "Chargement des conversations…" })).toBeInTheDocument();
  });

  it("ne rend à la page ni titre, ni texte", async () => {
    const listed = (await listPageConversations(identity)) as object[];
    expect(listed).toHaveLength(1);
    expect(Object.keys(listed[0]).sort()).toEqual(["createdAt", "id", "started", "state", "updatedAt"]);
    expect(JSON.stringify(listed)).not.toContain("Titre");
  });

  it("crée une conversation dont le cœur fige l’agent, et n’en garde rien s’il refuse", async () => {
    const spec = { instruction: "Réponds", functions: ["chercher"], provider: "codex", model: "gpt-6" };
    const { id } = await createPageConversation(identity, { spec });
    expect(native.invoke).toHaveBeenCalledWith("frame.agents.define", {
      subject: { kind: "page", module: "docs", reference: "docs/accueil" },
      conversation: id,
      spec,
    });
    expect(useAgents.getState().loaded[id]).toMatchObject({
      provider: "codex",
      model: "gpt-6",
      autonomy: "strict",
      started: false,
    });
    answers["frame.agents.define"] = () => Promise.reject(new Error("La fonction n’existe pas"));
    const before = useAgents.getState().headers.length;
    await expect(createPageConversation(identity, { spec })).rejects.toThrow("n’existe pas");
    expect(useAgents.getState().headers).toHaveLength(before);
  });

  it("une page ne place rien depuis une fonction ou une capture", async () => {
    await expect(createPageConversation({ ...identity, kind: "function" }, {})).rejects.toThrow("dans une page");
    await expect(createPageConversation({ ...identity, capture: true }, {})).rejects.toThrow("dans une page");
  });

  it("un panneau montre les conversations de sa page", async () => {
    const panel: FrameIdentity = { kind: "panel", module: "docs", reference: "docs/detail", host: "docs/accueil" };
    await listPageConversations(panel);
    expect(native.invoke).toHaveBeenCalledWith("frame.agents.mine", {
      subject: { kind: "panel", module: "docs", reference: "docs/accueil" },
    });
  });

  it("la liste ouvre, renomme, archive et demande une création à la page", async () => {
    const actions: unknown[] = [];
    render(
      <AgentSlotView
        identity={identity}
        slot={slotOf("", { kind: "list", conversation: undefined, canCreate: true })}
        shown
        onAction={(action) => actions.push(action)}
      />,
    );
    const row = await screen.findByRole("row", { name: /Titre c1/ });
    expect(screen.queryByRole("row", { name: /Titre autre/ })).toBeNull();
    await userEvent.click(row);
    await userEvent.click(screen.getByRole("button", { name: /Nouvelle conversation/ }));
    expect(actions).toEqual([{ open: "c1" }, { create: true }]);
    await userEvent.click(
      within(hoverRow(await screen.findByRole("row", { name: /Titre c1/ }))).getByRole("button", { name: "Renommer" }),
    );
    const field = within(await screen.findByRole("dialog")).getByRole("textbox", { name: /^Nom/ });
    await userEvent.clear(field);
    await userEvent.type(field, "Contrats");
    await userEvent.click(screen.getByRole("button", { name: "Renommer" }));
    await waitFor(() => expect(useAgents.getState().headers.find((h) => h.id === "c1")?.title).toBe("Contrats"));
  });

  it("quatre longues conversations restent fluides", async () => {
    const turns = Array.from({ length: 200 }, (_, n) => ({ ...stored("x").turns[0], id: `t${n}` }));
    database = ["a", "b", "c", "d"].map((id) => stored(id, { turns }));
    own = ["a", "b", "c", "d"];
    render(
      <main>
        {own.map((id) => (
          <div key={id}>{view(slotOf(id))}</div>
        ))}
      </main>,
    );
    await waitFor(() => expect(screen.getAllByRole("textbox", { name: /^Message à/ })).toHaveLength(4));
    // Chaque relevé borne ses tours affichés : quatre longues conversations ne montent pas 800 tours.
    expect(screen.getAllByText(/^Question [a-d]$|^Question x$/).length).toBeLessThan(400);
  });
});

describe("conversations liées à un document de la page", () => {
  const note = (id: string, title: string) => ({
    origin: { reference: "docs/accueil", title: "Accueil", agent: true, cwd: "/docs", document: { id, title } },
  });

  beforeEach(() => {
    database = [
      stored("a1", { ...note("notes/a.md", "Note A"), createdAt: 1_000 }),
      stored("b1", { ...note("notes/b.md", "Note B"), createdAt: 2_000 }),
      stored("a2", { ...note("notes/a.md", "Note A"), createdAt: 3_000 }),
      stored("libre", { createdAt: 4_000 }),
    ];
    own = ["a1", "b1", "a2", "libre"];
  });

  it("la conversation est créée avec son document, et la page retrouve celles d’un document", async () => {
    const spec = { instruction: "Aide à rédiger" };
    const { id } = await createPageConversation(identity, { spec, document: { id: "notes/c.md", title: "Note C" } });
    expect(useAgents.getState().loaded[id]?.origin?.document).toEqual({ id: "notes/c.md", title: "Note C" });
    // Gardé à l’enregistrement : l’en-tête relu reste valide.
    expect(useAgents.getState().headers.find((header) => header.id === id)?.origin?.document?.id).toBe("notes/c.md");
    await expect(createPageConversation(identity, { spec, document: { id: "" } })).rejects.toThrow("identifiant");
    await expect(createPageConversation(identity, { spec, document: { id: "x".repeat(201) } })).rejects.toThrow(
      "identifiant",
    );

    const listed = (await listPageConversations(identity, { document: "notes/a.md" })) as Array<{
      id: string;
      document?: unknown;
    }>;
    expect(listed.map((item) => item.id).sort()).toEqual(["a1", "a2"]);
    expect(listed[0]?.document).toEqual({ id: "notes/a.md", title: "Note A" });
    expect(((await listPageConversations(identity)) as unknown[]).length).toBe(4);
  });

  it("la liste range les conversations sous leur document, et rend le document avec la conversation", async () => {
    const actions: unknown[] = [];
    render(
      <AgentSlotView
        identity={identity}
        slot={slotOf("", { kind: "list", conversation: undefined })}
        shown
        onAction={(action) => actions.push(action)}
      />,
    );
    const group = await screen.findByRole("row", { name: /Note A/ });
    expect(within(group).getByText("2 conversations")).toBeInTheDocument();
    expect(screen.getByRole("row", { name: /Note B/ })).toBeInTheDocument();
    expect(screen.getByRole("row", { name: /Titre libre/ })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("row", { name: /Titre b1/ }));
    await userEvent.click(screen.getByRole("row", { name: /Titre libre/ }));
    // Un clic sur le document ouvre sa conversation la plus récente.
    await userEvent.click(group);
    expect(actions).toEqual([
      { open: "b1", document: "notes/b.md" },
      { open: "libre" },
      { open: "a2", document: "notes/a.md" },
    ]);
  });

  it("avec un document, la liste ne montre que ses conversations", async () => {
    render(view(slotOf("", { kind: "list", conversation: undefined, document: "notes/a.md" })));
    await screen.findByRole("row", { name: /Titre a1/ });
    expect(screen.getByRole("row", { name: /Titre a2/ })).toBeInTheDocument();
    expect(screen.queryByRole("row", { name: /Titre b1/ })).toBeNull();
    expect(screen.queryByRole("row", { name: /Note A/ })).toBeNull();
  });

  it("nouvelle conversation sur le modèle d’une autre : même agent, même document, montrée à la page", async () => {
    await act(() => useAgents.getState().load());
    await act(() => useAgents.getState().ensureLoaded("a2"));
    const id = await startLike("a2");
    expect(native.invoke).toHaveBeenCalledWith("agentPages.inherit", { from: "a2", to: id });
    expect(useAgents.getState().loaded[id]).toMatchObject({
      started: false,
      provider: "claude",
      origin: { reference: "docs/accueil", agent: true, document: { id: "notes/a.md", title: "Note A" } },
    });
    expect(useShell.getState().forked).toEqual({ page: "docs/accueil", from: "a2", to: id });

    // Le cœur refuse de reprendre l’agent : la conversation n’existe pas.
    answers["agentPages.inherit"] = () => Promise.reject(new Error("Agent de page illisible"));
    const before = useAgents.getState().headers.length;
    await expect(startLike("a2")).rejects.toThrow("illisible");
    expect(useAgents.getState().headers).toHaveLength(before);
  });

  it("la conversation est lue sans attendre la vérification du cœur, et n’est montrée qu’après", async () => {
    let verify: (ids: string[]) => void = () => undefined;
    answers["frame.agents.mine"] = () => new Promise<string[]>((resolve) => (verify = resolve));
    const placed = render(view(slotOf("a2")));
    await waitFor(() => expect(native.invoke).toHaveBeenCalledWith("conversations.get", { id: "a2" }));
    expect(within(placed.container).queryByText("Question a2")).toBeNull();
    act(() => verify(own));
    await within(placed.container).findByText("Question a2");
  });

  it("tenue par Alfred : nouvelle conversation et historique de la page, d’où reprendre un autre document", async () => {
    const actions: unknown[] = [];
    render(
      <AgentSlotView
        identity={identity}
        slot={slotOf("a2", { fill: true, topbar: true, managed: true })}
        shown
        onAction={(action) => actions.push(action)}
      />,
    );
    await screen.findByText("Question a2");
    const bar = () => useAgentPageBars.getState().bars["docs/accueil"];
    await waitFor(() => expect(bar()?.actions.map((action) => action.id)).toContain("history"));
    expect(bar()?.actions.map((action) => action.id)).toEqual(["new", "history", "open", "archive", "rename"]);
    act(() =>
      bar()
        ?.actions.find((action) => action.id === "new")
        ?.onPress?.(),
    );
    act(() =>
      bar()
        ?.actions.find((action) => action.id === "history")
        ?.onPress?.(),
    );
    const dialog = await screen.findByRole("dialog", { name: "Conversations de la page" });
    await userEvent.click(await within(dialog).findByRole("row", { name: /Titre b1/ }));
    expect(actions).toEqual([{ create: true }, { open: "b1", document: "notes/b.md" }]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});

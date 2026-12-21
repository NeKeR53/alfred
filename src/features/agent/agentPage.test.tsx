import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { hoverRow } from "../../../tests/support/rows";
import type { Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { ConversationTracking } from "./AgentPage";
// Le panneau de l’agent (`lazy()` dans AgentPage) déjà chargé : sur le runner Windows de la CI, sa première
// transformation par Vitest dépassait l’attente de `findByRole`. Le panneau se monte toujours par son `Suspense`.
import "./panel/AgentDetails";
import { compareConversations, type GitSummary } from "./ConversationList";
import type { AgentTask } from "./harness";
import type { Conversation, ConversationHeader } from "./model";
import { useAgentPreferences } from "./panel/agentPreferences";
import { AgentPageWithTracking, findConversationTitle, MainAgentPage, render } from "./socle.test-helper";
import { useAgents } from "./store";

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

function stored(id: string, title: string, at: number, patch: Partial<Conversation> = {}): Conversation {
  return {
    id,
    title,
    provider: "claude",
    cwd: "/espace",
    autonomy: "ask",
    createdAt: at,
    updatedAt: at,
    archived: false,
    unread: false,
    started: true,
    turns: [
      {
        id: `${id}-t1`,
        user: { text: `Bonjour ${title}`, attachments: [], contexts: [] },
        items: [],
        status: "done",
        startedAt: at,
        endedAt: at,
      },
    ],
    ...patch,
  };
}

const realLoad = useAgents.getState().load;
let database: Record<string, Conversation>;
let git: GitSummary | Error;
let settings: Record<string, unknown>;

beforeEach(() => {
  sessionStorage.clear();
  database = { c1: stored("c1", "Factures", 2_000) };
  git = { root: "/espace", files: [], additions: 0, deletions: 0, truncated: false };
  settings = {};
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "conversations.list")
      return Object.values(database)
        .sort((a, b) => b.updatedAt - a.updatedAt)
        .map(({ turns: _turns, ...header }) => header);
    if (command === "conversations.get") return structuredClone(database[args.id as string] ?? null);
    if (command === "settings.get") return settings[args.key as string] ?? null;
    if (command === "settings.getMany")
      return Object.fromEntries((args.keys as string[]).map((key) => [key, settings[key] ?? null]));
    if (command === "agentWorkspace.gitSummary") {
      if (git instanceof Error) throw git;
      return git;
    }
    return null;
  });
  useNotifications.setState({ items: [], toasts: [] });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    view: { kind: "agent" },
  });
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: false, load: realLoad });
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: null, textEditor: null },
    status: "idle",
  });
});

/**
 * Pastille Git de la saisie : une région `status` qui a du texte. Le relevé de Socle a aussi sa région d’annonce, vide
 * tant qu’aucune réponse ne se termine.
 */
const gitPill = () =>
  screen.queryAllByRole("status").find((status) => status.title || status.textContent?.includes("modifié"));
const findGitPill = () => waitFor(() => gitPill() ?? Promise.reject(new Error("Pas de pastille Git")));

/** La page Agent et, ouvert, son panneau de détail (AppShell ne monte le panneau qu’ouvert). */
function AgentPageAndPanel({ panel }: { panel: boolean }) {
  return (
    <>
      <MainAgentPage />
      {panel ? (
        <aside aria-label="Détail">
          <ConversationTracking withList={false} />
        </aside>
      ) : null}
    </>
  );
}

describe("page Agent", () => {
  it("fenêtre détachée : un espace illisible se dit dans un encart, la conversation affichée reste, « Réessayer » relit", async () => {
    const realStart = useShell.getState().start;
    const start = vi.fn(async () => useShell.setState({ startupError: null }));
    useShell.setState({ startupError: "Le cœur ne répond pas.", start });
    try {
      render(<AgentPageWithTracking />);
      await findConversationTitle("Factures");
      expect(await screen.findByText("Bonjour Factures")).toBeInTheDocument();
      expect(screen.getByText("L’espace de travail n’a pas pu être lu")).toBeInTheDocument();
      expect(screen.getByText("Le cœur ne répond pas.")).toBeInTheDocument();
      fireEvent.click(screen.getByRole("button", { name: "Réessayer" }));
      expect(start).toHaveBeenCalledTimes(1);
      await waitFor(() => expect(screen.queryByText("Le cœur ne répond pas.")).toBeNull());
      expect(screen.getByText("Bonjour Factures")).toBeInTheDocument();
    } finally {
      useShell.setState({ startupError: null, start: realStart });
    }
  });

  it("fenêtre principale : la panne du démarrage reste à l’accueil, pas dans la page Agent", async () => {
    useShell.setState({ startupError: "Le cœur ne répond pas." });
    try {
      render(<MainAgentPage />);
      await findConversationTitle("Alfred");
      expect(screen.queryByText("Le cœur ne répond pas.")).toBeNull();
    } finally {
      useShell.setState({ startupError: null });
    }
  });

  it("F2 met le titre d’un échange antérieur au fil en édition", async () => {
    database = { fil: stored("fil", "Alfred", 3_000, { thread: true }), c1: stored("c1", "Factures", 2_000) };
    render(<AgentPageWithTracking />);
    await findConversationTitle("Alfred");
    await act(() => useAgents.getState().open("c1"));
    await findConversationTitle("Factures");
    fireEvent.keyDown(window, { key: "F2" });
    expect(await screen.findByRole("textbox", { name: "Nom de la conversation" })).toHaveValue("Factures");
  });

  it("fenêtre principale : le fil porte le nom de l’agent, sans renommage ; un échange antérieur se renomme par F2", async () => {
    const user = userEvent.setup();
    database = { fil: stored("fil", "Alfred", 3_000, { thread: true }), c1: stored("c1", "Factures", 2_000) };
    render(<MainAgentPage />);
    await findConversationTitle("Alfred");
    expect(await screen.findByText("Bonjour Alfred")).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "F2" });
    expect(screen.queryByRole("textbox", { name: /Nom de la conversation/ })).toBeNull();
    await act(() => useAgents.getState().open("c1"));
    await findConversationTitle("Alfred · Factures");
    expect(screen.getByText("Échange antérieur au fil d’Alfred")).toBeInTheDocument();
    const page = within(screen.getByRole("region", { name: "Agent" }));
    expect(page.queryByText("Factures")).toBeNull();
    expect(page.queryByRole("button", { name: "Ouvrir le dossier dans l’explorateur" })).toBeNull();
    const bar = within(screen.getByRole("banner"));
    expect(bar.getByRole("button", { name: "Ouvrir le dossier dans l’explorateur" })).toBeEnabled();

    fireEvent.keyDown(window, { key: "F2" });
    const input = await screen.findByRole("textbox", { name: /Nom de la conversation/ });
    expect(input).toHaveValue("Factures");
    await user.clear(input);
    await user.type(input, "Factures de novembre{Enter}");
    await findConversationTitle("Alfred · Factures de novembre");
  });

  it("ouvre le dossier de travail dans l’explorateur, et dans l’éditeur une fois choisi", async () => {
    render(<AgentPageWithTracking />);
    await findConversationTitle("Factures");
    const editor = screen.getByRole("button", { name: "Ouvrir le dossier dans l’éditeur" });
    // Sans éditeur dans les réglages, le bouton reste visible mais grisé.
    expect(editor).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Ouvrir le dossier dans l’explorateur" }));
    await waitFor(() => expect(native.invoke).toHaveBeenCalledWith("agentWorkspace.openExplorer", { path: "/espace" }));

    act(() =>
      useAgentPreferences.setState({
        values: { shownModels: {}, titling: null, pageModel: null, textEditor: { command: 'code "{{directory}}"' } },
      }),
    );
    await waitFor(() => expect(editor).toBeEnabled());
    fireEvent.click(editor);
    await waitFor(() =>
      expect(native.invoke).toHaveBeenCalledWith("agentWorkspace.openEditor", {
        command: 'code "{{directory}}"',
        path: "/espace",
      }),
    );
  });

  it("montre l’état Git du dossier de travail sous la saisie et dans la carte « Modifications »", async () => {
    git = {
      root: "/espace",
      files: [
        { path: "a.txt", state: "modifié" },
        { path: "b.txt", state: "nouveau" },
      ],
      additions: 1200,
      deletions: 3,
      truncated: false,
    };
    render(<AgentPageWithTracking />);
    await findConversationTitle("Factures");
    const pill = await findGitPill();
    expect(pill).toHaveTextContent("2 fichiers modifiés");
    // DiffStat : compteurs visibles, et la phrase lue par le lecteur d’écran.
    expect(pill).toHaveTextContent("+1200−3");
    expect(pill).toHaveTextContent("1200 lignes ajoutées, 3 retirées");
    const card = within(screen.getByLabelText("Suivi des conversations")).getByRole("region", {
      name: "Modifications",
    });
    // Lignes de propriété : le dossier lu, puis ce qui n’est pas encore enregistré (DiffStat).
    expect(card).toHaveTextContent("Dossier de travail/espace");
    expect(card).toHaveTextContent("Non commitées+1200−3");
    expect(native.invoke).toHaveBeenCalledWith("agentWorkspace.gitSummary", { path: "/espace" });
  });

  it("fenêtre principale : le panneau de détail d’Alfred n’a ni liste de conversations, ni dossier de travail", async () => {
    render(
      <>
        <MainAgentPage />
        <aside aria-label="Détail">
          <ConversationTracking withList={false} />
        </aside>
      </>,
    );
    await findConversationTitle("Alfred");
    const panel = screen.getByLabelText("Détail");
    // Une seule conversation par agent (AP-42) ; le dossier et ses modifications sont chez Builder (agentDetails.test.tsx).
    await within(panel).findByRole("region", { name: "Travaux en cours" });
    expect(within(panel).queryByRole("button", { name: "Modifications et dossier" })).toBeNull();
    expect(within(panel).queryByRole("region", { name: "Conversations" })).toBeNull();
  });

  it("montre le plan de l’agent en tête du panneau de détail, avec l’état de chaque étape, mis à jour en direct", async () => {
    database.c1 = stored("c1", "Factures", 2_000, {
      plan: [
        { text: "Lire le guide", status: "completed" },
        { text: "Créer la page", status: "inProgress" },
        { text: "Vérifier la page", status: "pending" },
      ],
    });
    render(
      <>
        <MainAgentPage />
        <aside aria-label="Détail">
          <ConversationTracking withList={false} />
        </aside>
      </>,
    );
    await findConversationTitle("Alfred");
    const panel = screen.getByLabelText("Détail");
    const runs = (status: "responding" | "idle") =>
      act(() =>
        useAgents.setState((state) => ({
          runtime: { ...state.runtime, c1: { status, approvals: [], questions: [], queued: [], planLive: true } },
        })),
      );
    // L’agent est en veille : le plan d’une réponse passée n’est pas un travail en cours, ni un sujet du reste.
    await within(panel).findByRole("region", { name: "Travaux en cours" });
    expect(panel).not.toHaveTextContent("Créer la page");
    expect(within(panel).queryByRole("button", { name: /^Plan/ })).toBeNull();
    runs("responding");
    // Le plan est un travail en cours : son étape du moment, le reste au dépli.
    const section = await within(panel).findByRole("region", { name: "Travaux en cours" });
    const regions = within(panel).getAllByRole("region");
    expect(regions.indexOf(section)).toBe(1);
    expect(section).toHaveTextContent("Étape 2 sur 3");
    fireEvent.click(within(section).getByRole("button", { name: /Créer la page/ }));
    const steps = within(section).getAllByRole("row");
    // L’icône porte seule l’état, nommé pour les lecteurs d’écran ; aucun texte d’état à droite.
    expect(steps.map((row) => [row.textContent, within(row).getByRole("img").getAttribute("aria-label")])).toEqual([
      ["Lire le guide", "Faite"],
      ["Créer la page", "En cours"],
      ["Vérifier la page", "À faire"],
    ]);

    // Arrêté avant la fin de son plan : il ne reste pas affiché.
    runs("idle");
    expect(section).not.toHaveTextContent("Créer la page");
    runs("responding");
    expect(section).toHaveTextContent("Créer la page");

    act(() =>
      useAgents.setState((state) => ({
        loaded: {
          ...state.loaded,
          c1: {
            ...state.loaded.c1!,
            plan: [
              { text: "Lire le guide", status: "completed" },
              { text: "Créer la page", status: "completed" },
              { text: "Vérifier la page", status: "completed" },
            ],
          },
        },
      })),
    );
    // Terminé, il quitte les travaux en cours.
    expect(section).not.toHaveTextContent("Créer la page");
  });

  it("sans panneau de droite, le plan de la réponse en cours tient sur une ligne au-dessus de la saisie, tout le plan au survol", async () => {
    database.c1 = stored("c1", "Factures", 2_000, {
      plan: [
        { text: "Lire le guide", status: "completed" },
        { text: "Créer la page", status: "inProgress" },
        { text: "Vérifier la page", status: "pending" },
      ],
    });
    const user = userEvent.setup();
    render(<MainAgentPage />);
    await findConversationTitle("Alfred");
    // Plan d’une réponse passée : rien au-dessus de la saisie.
    expect(screen.queryByRole("button", { name: /^Étape \d/ })).toBeNull();
    act(() =>
      useAgents.setState((state) => ({
        runtime: {
          ...state.runtime,
          c1: { status: "responding", approvals: [], questions: [], queued: [], planLive: true },
        },
      })),
    );
    const line = await screen.findByRole("button", { name: "Étape 2 sur 3 : Créer la page" });
    expect(line).toHaveTextContent("2/3");
    expect(line).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("list", { name: "Étapes du plan" })).toBeNull();
    await user.hover(line);
    const list = await screen.findByRole("list", { name: "Étapes du plan" });
    expect(
      within(list)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual(["1/3Lire le guide", "2/3Créer la page", "3/3Vérifier la page"]);
    await user.unhover(line);
    await waitFor(() => expect(screen.queryByRole("list", { name: "Étapes du plan" })).toBeNull());

    // L’agent avance : la ligne suit.
    act(() =>
      useAgents.setState((state) => ({
        loaded: {
          ...state.loaded,
          c1: {
            ...state.loaded.c1!,
            plan: [
              { text: "Lire le guide", status: "completed" },
              { text: "Créer la page", status: "completed" },
              { text: "Vérifier la page", status: "inProgress" },
            ],
          },
        },
      })),
    );
    expect(await screen.findByRole("button", { name: "Étape 3 sur 3 : Vérifier la page" })).toHaveTextContent("3/3");

    // Réponse finie : la ligne s’en va.
    act(() =>
      useAgents.setState((state) => ({
        runtime: { ...state.runtime, c1: { status: "idle", approvals: [], questions: [], queued: [], planLive: true } },
      })),
    );
    await waitFor(() => expect(screen.queryByRole("button", { name: /^Étape \d/ })).toBeNull());
  });

  it("panneau de droite ouvert, le plan n’est que dans le panneau ; replié, il revient au-dessus de la saisie", async () => {
    database.c1 = stored("c1", "Factures", 2_000, {
      plan: [
        { text: "Lire le guide", status: "completed" },
        { text: "Créer la page", status: "inProgress" },
      ],
    });
    const view = render(<AgentPageAndPanel panel />);
    await findConversationTitle("Alfred");
    act(() =>
      useAgents.setState((state) => ({
        runtime: {
          ...state.runtime,
          c1: { status: "responding", approvals: [], questions: [], queued: [], planLive: true },
        },
      })),
    );
    expect(await within(screen.getByLabelText("Détail")).findByText("Étape 2 sur 2")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Étape \d/ })).toBeNull();
    // Le panneau se replie (AppShell le démonte) : la ligne apparaît.
    view.rerender(<AgentPageAndPanel panel={false} />);
    expect(await screen.findByRole("button", { name: "Étape 2 sur 2 : Créer la page" })).toBeInTheDocument();
    // Il se rouvre : elle disparaît.
    view.rerender(<AgentPageAndPanel panel />);
    await waitFor(() => expect(screen.queryByRole("button", { name: /^Étape \d/ })).toBeNull());
  });

  it("montre les tâches de fond de la conversation, leur durée, un arrêt par tâche et le compte des finies", async () => {
    const now = Date.now();
    const task = (taskId: string, patch: Partial<AgentTask>): AgentTask => ({
      taskId,
      kind: "command",
      title: taskId,
      background: true,
      status: "running",
      startedAt: now - 61_000,
      stoppable: true,
      ...patch,
    });
    const tasks = Object.fromEntries(
      [
        task("npm run dev", {}),
        task("Relire le module", { kind: "agent", background: false, startedAt: now - 2_000, detail: "Relis tout" }),
        // Une commande courte qui bloque la réponse n’est pas une tâche.
        task("ls", { background: false, startedAt: now - 1_000 }),
        task("cargo build", { background: false, startedAt: now - 40_000, status: "failed", endedAt: now - 1_000 }),
        task("echo", { status: "completed", endedAt: now - 500, stoppable: false }),
        task("codex", { stoppable: false, title: "sleep 60" }),
      ].map((item) => [item.taskId, item]),
    );
    const stopTask = vi.fn(async () => undefined);
    useAgents.setState({ stopTask });
    render(
      <>
        <MainAgentPage />
        <aside aria-label="Détail">
          <ConversationTracking withList={false} />
        </aside>
      </>,
    );
    await findConversationTitle("Alfred");
    act(() =>
      useAgents.setState((state) => ({
        runtime: {
          ...state.runtime,
          c1: {
            ...(state.runtime.c1 ?? { status: "idle", approvals: [], questions: [], queued: [] }),
            tasks,
            taskActivities: {
              "Relire le module": [
                {
                  itemId: "t1",
                  kind: "command",
                  title: "Commande",
                  detail: "cat a.txt",
                  content: "girafe",
                  status: "running",
                },
              ],
            },
          },
        },
      })),
    );
    const section = await within(screen.getByLabelText("Détail")).findByRole("region", {
      name: "Travaux en cours",
    });
    const rows = within(within(section).getByRole("list")).getAllByRole("listitem");
    expect(rows.map((row) => row.textContent?.replace(/\d+ s$/, ""))).toEqual([
      "npm run dev1 min ",
      "sleep 601 min ",
      // Une ligne par tâche : ni étape dessous, ni icône (D-719).
      "Relire le module",
    ]);
    // La ligne ouvre une modale : le déroulé n’est jamais dans le panneau.
    fireEvent.click(within(section).getByRole("button", { name: "Relire le module" }));
    const dialog = screen.getByRole("dialog", { name: "Relire le module" });
    expect(within(dialog).getByRole("button", { name: "Mission" })).toBeInTheDocument();
    expect(dialog).toHaveTextContent("cat a.txt");
    fireEvent.click(within(dialog).getAllByRole("button", { name: "Fermer" })[0] as HTMLElement);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // Panneau de l’agent (AP-17) : ce qui tourne en arrière-plan est dans les travaux en cours, juste après l’en-tête.
    expect(within(screen.getByLabelText("Détail")).getAllByRole("region").indexOf(section)).toBe(1);
    // Sans arrêt possible (Codex), pas de bouton.
    expect(within(section).queryByRole("button", { name: "Arrêter sleep 60" })).toBeNull();
    fireEvent.click(within(section).getByRole("button", { name: "Arrêter npm run dev" }));
    expect(stopTask).toHaveBeenCalledWith("c1", "npm run dev");
    expect(section).toHaveTextContent("2 terminées");
    expect(within(section).getByText("1 en échec")).toBeInTheDocument();
    fireEvent.click(within(section).getByRole("button", { name: /2 terminées/ }));
    expect(within(section).getByText("cargo build")).toBeInTheDocument();
  });

  it("sans plan, le panneau de détail n’a pas de section Plan", async () => {
    render(
      <aside aria-label="Détail">
        <MainAgentPage />
        <ConversationTracking withList={false} />
      </aside>,
    );
    await findConversationTitle("Alfred");
    expect(
      await within(screen.getByLabelText("Détail")).findByRole("region", { name: "Travaux en cours" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Plan/ })).toBeNull();
    expect(screen.queryByText(/^Étape \d/)).toBeNull();
  });

  it("une conversation rouverte montre le bilan à la fin de chaque suite de messages, jamais entre deux", async () => {
    const at = 1_000_000;
    const done = (id: string, startedAt: number, endedAt: number, files?: string[]) => ({
      id,
      user: { text: `Demande ${id}`, attachments: [], contexts: [] },
      items: [{ kind: "message" as const, id: `${id}-m`, content: `Réponse ${id}` }],
      status: "done" as const,
      startedAt,
      endedAt,
      ...(files ? { commit: `commit-${id}`, changedFiles: files } : {}),
    });
    database = {
      c1: stored("c1", "Factures", at, {
        turns: [
          done("t1", at, at + 4_000, ["a.md"]),
          // Envoyé pendant la réponse : parti de la file aussitôt après.
          done("t2", at + 4_010, at + 9_000, ["b.md"]),
          // Le lendemain : une autre suite.
          done("t3", at + 86_400_000, at + 86_410_000, ["c.md"]),
        ],
      }),
    };
    render(<AgentPageWithTracking />);
    await screen.findByText("Réponse t3");
    const summaries = screen.getAllByRole("region", { name: "Bilan des modifications" });
    expect(summaries.map((summary) => within(summary).getByRole("heading").textContent)).toEqual([
      "2 fichiers de l’espace de travail modifiés",
      "1 fichier de l’espace de travail modifié",
    ]);
    // Le premier bilan suit la réponse du deuxième message, pas celle du premier.
    expect(screen.getByText("Réponse t2").compareDocumentPosition(summaries[0])).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  });

  it("pendant une réponse, ni bilan ni pastille Git ne marquent une fin", async () => {
    git = {
      root: "/espace",
      files: [{ path: "a.txt", state: "modifié" }],
      additions: 1,
      deletions: 0,
      truncated: false,
    };
    database = {
      c1: stored("c1", "Factures", 2_000, {
        turns: [
          {
            id: "t1",
            user: { text: "Ajoute", attachments: [], contexts: [] },
            items: [{ kind: "message", id: "m1", content: "Fait." }],
            status: "done",
            startedAt: 2_000,
            endedAt: 3_000,
            commit: "c-1",
            changedFiles: ["a.txt"],
          },
        ],
      }),
    };
    render(<AgentPageWithTracking />);
    expect(await screen.findByRole("region", { name: "Bilan des modifications" })).toBeInTheDocument();
    expect(await screen.findByText("1 fichier modifié")).toBeInTheDocument();
    // Un deuxième message part juste après : l’agent répond.
    act(() =>
      useAgents.setState((state) => {
        const current = state.loaded.c1;
        return {
          loaded: {
            ...state.loaded,
            c1: {
              ...current,
              turns: [
                ...current.turns,
                {
                  id: "t2",
                  user: { text: "Et ceci", attachments: [], contexts: [] },
                  items: [],
                  status: "running",
                  startedAt: 3_500,
                },
              ],
            },
          },
          runtime: { ...state.runtime, c1: { status: "responding", approvals: [], questions: [], queued: [] } },
        };
      }),
    );
    await waitFor(() => expect(screen.queryByRole("region", { name: "Bilan des modifications" })).toBeNull());
    expect(screen.queryByText("1 fichier modifié")).toBeNull();
  });

  it("signale un dépôt illisible, sans pastille", async () => {
    git = new Error("Ce dossier n’est pas un dépôt Git.");
    render(<AgentPageWithTracking />);
    expect(await screen.findByText("1 dépôt indisponible.")).toBeInTheDocument();
    expect(gitPill()).toBeUndefined();
  });

  it("comme OneApp : pas de suppression dans la barre, origine et date au-dessus du relevé, pastille Git sur la ligne du modèle", async () => {
    database = {
      c1: stored("c1", "Factures", 2_000, { origin: { reference: "compta/factures", title: "Factures du mois" } }),
    };
    git = {
      root: "/espace",
      files: [{ path: "a.txt", state: "modifié" }],
      additions: 1,
      deletions: 0,
      truncated: false,
    };
    render(<AgentPageWithTracking />);
    // Une conversation de page ne s’ouvre plus d’elle-même au démarrage (AP-17) : le fil d’Alfred d’abord.
    await findConversationTitle("Alfred");
    await act(() => useAgents.getState().open("c1"));
    await findConversationTitle("Factures");
    expect(screen.queryByRole("button", { name: "Supprimer la conversation" })).toBeNull();
    expect(
      within(screen.getByRole("region", { name: "Conversation de Factures" })).getByText(/^Depuis Factures du mois · /),
    ).toBeInTheDocument();
    const pill = await findGitPill();
    expect(pill.closest('[role="group"][aria-label="Réglages de la conversation"]')).not.toBeNull();
  });

  it("le suivi liste toutes les conversations comme OneApp : état ou heure, archiver au survol", async () => {
    const today = new Date();
    today.setHours(14, 2, 0, 0);
    const at = today.getTime();
    database = {
      c1: stored("c1", "Ancienne", at - 5_000, { updatedAt: Date.UTC(2026, 0, 5, 12), lastStatus: "done" }),
      c2: stored("c2", "Récente", at - 1_000, { updatedAt: at, unread: true, lastStatus: "error" }),
      // Le fil d’Alfred, ouvert au chargement : les non-lues le restent.
      c3: stored("c3", "Lue", at - 3_000, { updatedAt: at, lastStatus: "cancelled", thread: true }),
      c4: stored("c4", "Plus récente", at, { unread: true, lastStatus: "done" }),
    };
    render(<AgentPageWithTracking />);
    const panel = await screen.findByLabelText("Suivi des conversations");
    // Une seule carte, résumée par ce qui demande l’utilisateur ; plus de cartes par état.
    const list = await within(panel).findByRole("region", { name: "Conversations" });
    expect(within(panel).queryByRole("region", { name: "À traiter" })).toBeNull();
    expect(within(panel).queryByRole("region", { name: "Terminées" })).toBeNull();
    await waitFor(() => expect(list).toHaveTextContent("1 à traiter"));
    // La plus récemment créée d’abord, quel que soit son état, dans l’arbre des conversations (TreeView).
    const tree = within(list).getByRole("treegrid", { name: "Conversations" });
    const rows = within(tree).getAllByRole("row");
    expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual(["Plus récente", "Récente", "Lue", "Ancienne"]);
    // L’état à droite de la ligne ; en veille, l’heure de la dernière activité.
    expect(within(tree).getByRole("row", { name: "Récente" })).toHaveTextContent("En échec");
    expect(within(tree).getByRole("row", { name: "Plus récente" })).toHaveTextContent("À consulter");
    const read = within(tree).getByRole("row", { name: "Lue" });
    expect(read).toHaveTextContent("14:02");
    expect(read).not.toHaveTextContent("En échec");
    // Un autre jour : le jour et le mois.
    expect(within(tree).getByRole("row", { name: "Ancienne" })).toHaveTextContent("5 janv.");
    // Chaque conversation s’archive depuis sa ligne, pas seulement les terminées.
    for (const title of ["Plus récente", "Récente", "Lue", "Ancienne"]) {
      hoverRow(within(tree).getByRole("row", { name: title }));
      expect(within(tree).getByRole("button", { name: `Archiver ${title}`, hidden: true })).toBeInTheDocument();
    }
  });

  it("le suivi range les délégués sous leur coordinatrice, dépliée tant que l’un d’eux travaille", async () => {
    const delegate = (id: string, key: string, at: number, patch: Partial<Conversation> = {}) =>
      stored(id, `${key} · délégué`, at, { parent: "vq3", taskKey: key, ...patch });
    database = {
      vq3: stored("vq3", "Ventes Q3", 1_000, { coordinator: true }),
      d1: delegate("d1", "ventes", 1_100),
      d2: delegate("d2", "demandes", 1_200, { unread: true, lastStatus: "done" }),
      d3: delegate("d3", "documentation", 1_300),
      // La plus récente : la page l’ouvre d’elle-même.
      demo: stored("demo", "Préparer la démo", 5_000),
    };
    render(<AgentPageWithTracking />);
    await findConversationTitle("Préparer la démo");
    const panel = await screen.findByLabelText("Suivi des conversations");
    const tree = await within(panel).findByRole("treegrid", { name: "Conversations" });
    // Tant qu’aucun délégué ne travaille, la coordinatrice est repliée : ses délégués n’ont pas de ligne.
    const coordinator = within(tree).getByRole("row", { name: "Ventes Q3" });
    expect(coordinator).toHaveAttribute("aria-expanded", "false");
    expect(within(tree).queryByRole("row", { name: "ventes" })).toBeNull();

    // Un délégué se met au travail : elle se déplie, ses délégués dessous, dans l’ordre où elle les a lancés.
    act(() =>
      useAgents.setState({ runtime: { d1: { status: "responding", approvals: [], questions: [], queued: [] } } }),
    );
    await waitFor(() =>
      expect(within(tree).getByRole("row", { name: "Ventes Q3" })).toHaveAttribute("aria-expanded", "true"),
    );
    const rows = within(tree).getAllByRole("row");
    expect(rows.map((row) => [row.getAttribute("aria-label"), row.getAttribute("aria-level")])).toEqual([
      ["Préparer la démo", "1"],
      ["Ventes Q3", "1"],
      ["ventes", "2"],
      ["demandes", "2"],
      ["documentation", "2"],
    ]);
    // La coordinatrice montre le délégué au travail ; chaque délégué garde son état.
    expect(within(tree).getByRole("row", { name: "Ventes Q3" })).toHaveTextContent("Au travail");
    expect(within(tree).getByRole("row", { name: "ventes" })).toHaveTextContent("Au travail");
    expect(within(tree).getByRole("row", { name: "demandes" })).toHaveTextContent("À consulter");

    // Un clic ouvre le délégué.
    await userEvent.setup().click(within(tree).getByRole("row", { name: "demandes" }));
    await findConversationTitle("demandes · délégué");

    // Coordinatrice archivée : ses délégués remontent en haut et disent de qui ils sont les délégués.
    act(() =>
      useAgents.setState((state) => ({
        headers: state.headers.map((header) => (header.id === "vq3" ? { ...header, archived: true } : header)),
      })),
    );
    await waitFor(() =>
      expect(within(tree).getByRole("row", { name: "ventes · délégué de Ventes Q3" })).toHaveAttribute(
        "aria-level",
        "1",
      ),
    );
    expect(within(tree).queryByRole("row", { name: "Ventes Q3" })).toBeNull();
  });

  it("le suivi résume les conversations au travail quand rien n’attend l’utilisateur", async () => {
    render(<AgentPageWithTracking />);
    const panel = await screen.findByLabelText("Suivi des conversations");
    const list = await within(panel).findByRole("region", { name: "Conversations" });
    act(() =>
      useAgents.setState({ runtime: { c1: { status: "responding", approvals: [], questions: [], queued: [] } } }),
    );
    await waitFor(() => expect(list).toHaveTextContent("1 au travail"));
    const row = within(list).getByRole("row", { name: "Factures" });
    expect(row).toHaveTextContent("Au travail");
  });

  it("archiver notifie aussitôt, avec « Annuler »", async () => {
    render(<AgentPageWithTracking />);
    await findConversationTitle("Factures");
    fireEvent.click(screen.getAllByRole("button", { name: "Archiver Factures" })[0]);
    const item = useNotifications.getState().items[0];
    expect(item?.title).toBe("Conversation archivée");
    expect(item?.action?.label).toBe("Annuler");
  });

  it("affiche le bandeau d’échec de chargement avec « Réessayer » quand le magasin l’expose", async () => {
    const load = vi.fn(async () => undefined);
    render(<AgentPageWithTracking />);
    await findConversationTitle("Factures");
    act(() => useAgents.setState({ loadError: "Base illisible.", load } as never));
    expect(await screen.findByText("L’historique des agents n’a pas pu être chargé.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Réessayer" }));
    expect(load).toHaveBeenCalled();
    act(() => useAgents.setState({ loadError: undefined } as never));
  });

  it("affiche l’échec d’enregistrement près de la saisie avec « Réessayer la sauvegarde »", async () => {
    const retrySave = vi.fn(async () => undefined);
    render(<AgentPageWithTracking />);
    await findConversationTitle("Factures");
    act(() =>
      useAgents.setState({
        saveError: "Les conversations n’ont pas pu être enregistrées : disque plein",
        retrySave,
      } as never),
    );
    expect(await screen.findByText(/n’ont pas pu être enregistrées : disque plein/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Réessayer la sauvegarde" }));
    expect(retrySave).toHaveBeenCalled();
    act(() => useAgents.setState({ saveError: undefined, retrySave: undefined } as never));
  });
});

describe("tri du suivi", () => {
  const header = (id: string, createdAt: number, updatedAt: number): ConversationHeader => {
    const { turns: _turns, ...rest } = stored(id, id, createdAt, { updatedAt });
    return rest;
  };

  it("classe chaque carte par création, la plus récente d’abord, comme la liste des agents de OneApp", () => {
    const old = header("ancienne", 1, 50);
    const recent = header("récente", 10, 20);
    // La plus récemment créée d’abord, même si l’autre vient d’écrire : une ligne ne saute pas à chaque message.
    expect(compareConversations(old, recent)).toBeGreaterThan(0);
    expect(compareConversations(recent, old)).toBeLessThan(0);
  });
});

/**
 * Panneau de droite d’un agent (AP-108) : le suivi d’office (ce qui attend, tourne, arrive, a été produit), la fiche par le
 * bouton à côté du nom (réglée sur place). Panne dite à sa place, service muet, aucune différence Git.
 */
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Snapshot } from "../../../lib/types";
import { forgetDomainStores } from "../../../shell/domainStore";
import { useNotifications } from "../../../shell/notifications";
import { useActivityView } from "../../../shell/openActivity";
import { useShell } from "../../../shell/store";
import { builtInAgents } from "../../roster/store";
import { ConversationTracking } from "../AgentPage";
import { toggleAgentProfile } from "../conversationViews";
import type { Conversation } from "../model";
import { findConversationTitle, MainAgentPage, render } from "../socle.test-helper";
import { useAgents } from "../store";
import "../../../app/register";
import "../../agentPanel/AgentActivity";
import "../../agentPanel/AgentProfile";
import "./FilePanel";
import { nextMinute } from "../minute";
import { FILES_KEPT_MS } from "../transcript/turnFiles";
import { sandboxOf } from "./agentPanelData";
import { useAgentPreferences } from "./agentPreferences";

const native = vi.hoisted(() => {
  return { invoke: vi.fn() };
});
vi.mock("../../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: vi.fn(() => () => undefined),
}));
vi.mock("../harness", async (original) => ({
  ...(await original<typeof import("../harness")>()),
  listModels: vi.fn(async () => []),
}));

const NOW = Date.now();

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
        endedAt: at + 1_000,
      },
    ],
    ...patch,
  };
}

const veille = {
  id: "veille",
  name: "Veille",
  mission: "Surveille mes mails et me prévient de ce qui demande une action.",
  instructions: "",
  skills: ["gog", "atls"],
  provider: "claude",
  model: "sonnet",
  effort: null,
  capabilities: ["memory"],
  triggers: ["releve"],
  builtIn: false,
  createdBy: "user",
  available: true,
  memorySource: "agent:veille",
};
const alfredData = {
  exchanges: {
    items: [
      {
        id: "task:1",
        kind: "missionConfided",
        direction: "out",
        peer: "veille",
        peerName: "Veille",
        text: "Trier les mails de la semaine.",
        status: "running",
        at: NOW - 60_000,
      },
    ],
  },
  notebook: { notes: 14, last: { path: "clients.md", at: NOW - 3_600_000, excerpt: "Paul préfère un appel." } },
  activity: { days: 7, turns: 46, errors: 1, workMs: 7_800_000, tokens: 1_200_000 },
};

let database: Record<string, Conversation>;
let panels: Record<string, unknown>;
let panelHang: boolean;
let waiting: { id: string; conversation: string; question: string }[];
let activities: unknown[];
let workers: unknown[];
let automations: unknown[];
let creator: boolean;
let folders: { path: string; label: string; writable: boolean }[];

beforeEach(() => {
  sessionStorage.clear();
  localStorage.clear();
  forgetDomainStores();
  database = {
    alfred: stored("alfred", "Alfred", NOW - 10_000, { thread: true }),
    passe: stored("passe", "Factures de novembre", NOW - 100_000),
    "veille-fil": stored("veille-fil", "Veille", NOW - 20_000, { agent: "veille", thread: true }),
    builder: stored("builder", "Builder", NOW - 30_000, { agent: "builder", thread: true }),
  };
  panels = {};
  panelHang = false;
  waiting = [];
  activities = [];
  workers = [];
  automations = [];
  creator = true;
  folders = [{ path: "/Users/moi/Documents/Factures", label: "Factures", writable: false }];
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    switch (command) {
      case "conversations.list":
        return Object.values(database)
          .sort((a, b) => b.updatedAt - a.updatedAt)
          .map(({ turns: _turns, ...header }) => header);
      case "conversations.get":
        return structuredClone(database[args.id as string] ?? null);
      case "settings.getMany":
        return Object.fromEntries((args.keys as string[]).map((key) => [key, null]));
      case "roster.list":
        return {
          agents: [...builtInAgents().map((agent) => ({ ...agent, available: true })), veille],
          creator,
        };
      case "roster.folders.list":
        return folders;
      case "roster.folders.check":
        return Object.fromEntries(
          folders.filter(({ path }) => path.startsWith("/Volumes/")).map(({ path }) => [path, "missing"]),
        );
      case "roster.panel": {
        if (panelHang) return new Promise(() => undefined);
        const agent = String(args.agent);
        return {
          agent,
          exchanges: { items: [] },
          notebook: { notes: 0 },
          activity: { days: 7, turns: 0, errors: 0, workMs: 0, tokens: null },
          activities: { activities, workers, shown: true },
          ...((panels[agent] as object | undefined) ?? {}),
        };
      }
      case "pill.state":
        return { phase: { kind: "closed" }, question: null, pending: 0, preview: null, shortcut: "", waiting };
      case "automations.list":
        return { automations, functions: [], baseUrl: null };
      case "automations.runNow":
        return { ok: true, output: null };
      case "pill.activities.stop":
      case "pill.activities.stopTask":
        return { stopped: true };
      case "schedules.list":
      case "webhooks.list":
        return [];
      default:
        return null;
    }
  });
  useNotifications.setState({ items: [], toasts: [] });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    view: { kind: "agent" },
  });
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: false });
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: null, textEditor: null },
    status: "idle",
  });
});

function Page() {
  return (
    <>
      <MainAgentPage />
      <aside aria-label="Détail">
        <ConversationTracking withList={false} />
      </aside>
    </>
  );
}

const panel = () => screen.getByLabelText("Détail");
const inPanel = () => within(panel());
/** Lignes du suivi, dans l’ordre. */
const lines = () =>
  inPanel()
    .queryAllByRole("listitem")
    .map((row) => row.textContent ?? "");
const line = async (text: RegExp) => {
  const label = await inPanel().findByText(text);
  return label.closest("li")!;
};
const calls = (command: string) =>
  native.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);

/** Fait échouer une commande ; les autres répondent. */
function refuse(command: string, reason: string) {
  const answer = native.invoke.getMockImplementation()!;
  native.invoke.mockImplementation(async (name: string, args: Record<string, unknown> = {}) => {
    if (name === command) throw new Error(reason);
    return answer(name, args);
  });
}

function automation(id: string, name: string, patch: object = {}) {
  return {
    id,
    name,
    action: { kind: "agent", instruction: "Fais.", maxMinutes: 5 },
    summary: "",
    trigger: { kind: "cron", cron: "0 8 * * *" },
    enabled: true,
    status: "active",
    problem: null,
    createdBy: "user",
    running: false,
    lastRunAt: null,
    lastStatus: null,
    lastError: null,
    lastTrigger: null,
    lastConversation: null,
    nextRunAt: new Date(NOW + 3_600_000).toISOString(),
    scriptFile: null,
    url: null,
    ...patch,
  };
}
const inMinutes = (minutes: number) => new Date(NOW + minutes * 60_000).toISOString();

async function openAgent(id: string, title: string) {
  await act(() => useAgents.getState().open(id));
  await findConversationTitle(title);
}

/** Ouvre la fiche, comme le bouton à côté du nom. */
async function openProfile(name: string) {
  act(() => toggleAgentProfile());
  return inPanel().findByRole("region", { name });
}

describe("relances prévues", () => {
  const watch = (id: string, label: string, minutes: number) => ({
    id,
    conversation: "alfred",
    event: "ci/done",
    label,
    deadline: NOW + minutes * 60_000,
    status: "waiting",
  });
  const answerWatches = (watches: () => unknown[]) => {
    const answer = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation(async (name: string, args: Record<string, unknown> = {}) =>
      name === "agents.watches.list" && args.conversation === "alfred" ? watches() : answer(name, args),
    );
  };

  it("une relance se lit à droite seulement, même après les automatisations, et s’annule d’ici", async () => {
    let left = [watch("w1", "la compilation", 600)];
    answerWatches(() => left);
    automations = [1, 2, 3, 4].map((hour) =>
      automation(`a${hour}`, `Passage ${hour}`, { nextRunAt: inMinutes(hour * 60) }),
    );
    render(<Page />);
    await findConversationTitle("Alfred");
    await waitFor(() => expect(lines().some((text) => text.includes("Relance à la fin de la compilation"))).toBe(true));
    // Une seule fois dans la page : ni dans le fil, ni au-dessus de la saisie.
    expect(screen.getAllByText(/Relance à la fin de/)).toHaveLength(1);
    fireEvent.click(inPanel().getByRole("button", { name: /Relance à la fin de la compilation/ }));
    const modal = await screen.findByRole("dialog", { name: "Relance à la fin de la compilation" });
    expect(modal).toHaveTextContent("Au plus tard");
    left = [];
    fireEvent.click(within(modal).getByRole("button", { name: "Annuler la relance" }));
    await waitFor(() => expect(calls("agents.watches.cancel")).toEqual([{ id: "w1" }]));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("une lecture en panne se dit à droite", async () => {
    refuse("agents.watches.list", "Base occupée");
    render(<Page />);
    await waitFor(() => expect(panel()).toHaveTextContent("Suivis non lusBase occupée"));
  });
});

describe("suivi d’un agent (AP-108)", () => {
  it("Alfred ne montre que son travail ; ce qu’il a confié se suit chez l’agent, les questions restent (AP-115)", async () => {
    // Même quand rien ne tourne d’autre : la mission ne se dit pas sous la marque d’Alfred.
    panels.alfred = alfredData;
    waiting = [{ id: "q1", conversation: "agent:veille", question: "Quel projet Jira ?" }];
    const mission = stored("mission", "Devis · délégué", NOW, {
      agent: "veille",
      parent: "alfred",
      lastStatus: "running",
    });
    const worker = stored("worker", "Recherche · délégué", NOW, { parent: "passe", lastStatus: "running" });
    Object.assign(database, { mission, worker });
    const activity = (id: string, label: string, source: string, target?: string) => ({
      id,
      kind: "work",
      label,
      source,
      startedAt: NOW - 5_000,
      stoppable: true,
      ...(target ? { open: { kind: "conversation", target } } : {}),
    });
    activities = [
      activity("a1", "Je relis les nouveaux tickets", "Alfred", "alfred"),
      activity("a2", "J’écoute la réunion", "Réunions"),
      activity("a3", "Je lis la boîte", "Veille", "veille-fil"),
      activity("a4", "Tri des mails", "Automatisations", "passage-inconnu"),
    ];
    const task = (conversation: string, title: string) => ({
      conversation,
      title,
      step: "Lit",
      startedAt: NOW - 9_000,
    });
    workers = [
      { id: "veille", name: "Veille", tasks: [task("veille-fil", "Trie les mails"), task("mission", "Devis")] },
      // La réponse en cours d’Alfred se lit et s’arrête à gauche : elle ne se répète pas ici.
      { id: "alfred", name: "Alfred", tasks: [task("alfred", "Fil")] },
      { id: "worker", name: "Worker", tasks: [task("worker", "Recherche")] },
    ];
    automations = [
      automation("tri", "Tri des mails", { owner: "veille", running: true, lastRunAt: inMinutes(-1) }),
      automation("matin", "Point du matin"),
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    await waitFor(() => expect(lines()).toHaveLength(4));
    expect(lines()[0]).toContain("Je relis les nouveaux tickets");
    expect(lines()[1]).toContain("J’écoute la réunion");
    expect(lines()[2]).toContain("Recherche");
    expect(lines()[3]).toContain("Point du matin");
    expect(inPanel().queryByRole("heading")).toBeNull();
    // La question dit qui la pose ; « Voir » ramène la carte, la croix la retire.
    expect(panel()).toHaveTextContent("VeilleQuel projet Jira ?");
    fireEvent.click(inPanel().getByRole("button", { name: "Voir" }));
    expect(calls("pill.reveal")).toEqual([{ question: "q1" }]);
    fireEvent.click(inPanel().getByRole("button", { name: /Fermer/ }));
    expect(calls("pill.forget")).toEqual([{ question: "q1" }]);
    fireEvent.click(inPanel().getByRole("button", { name: "Arrêter Je relis les nouveaux tickets" }));
    await waitFor(() => expect(calls("pill.activities.stop")).toEqual([{ id: "a1" }]));
    fireEvent.click(inPanel().getByRole("button", { name: "Arrêter Recherche" }));
    await waitFor(() => expect(calls("pill.activities.stopTask")).toEqual([{ conversation: "worker" }]));
    // Rien n’est perdu : tout est chez Veille.
    await openAgent("veille-fil", "Veille");
    await waitFor(() => expect(panel()).toHaveTextContent("Je lis la boîte"));
    await waitFor(() => expect(panel()).toHaveTextContent("Tri des mails"));
    expect(panel()).toHaveTextContent("Devis");
    for (const other of ["tickets", "réunion", "Recherche"]) expect(panel()).not.toHaveTextContent(other);
  });

  it("Alfred n’a que ses automatisations : celle d’un autre agent est chez lui, même en échec ou arrêtée (AP-140)", async () => {
    const problem = "Elle lance un agent directement. Elle doit passer par un script.";
    const stopped = { status: "invalid", stopped: true, problem };
    automations = [
      automation("matin", "Point du matin", { owner: "alfred" }),
      automation("tri", "Tri des mails", { owner: "veille", nextRunAt: inMinutes(5) }),
      automation("releve", "Relève", { owner: "veille", lastStatus: "error", lastError: "Jeton expiré" }),
      // Une ancienne étape sans agent nommé ne la rend pas à Alfred : seul le responsable compte.
      automation("disque", "Disque", {
        ...stopped,
        owner: "veille",
        action: { kind: "steps", steps: [{ agent: { instruction: "Regarde.", maxMinutes: 5 }, input: {} }] },
      }),
      automation("pause", "Bilan", { owner: "veille", status: "paused", enabled: false, problem: "module absent" }),
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    await waitFor(() => expect(lines()).toHaveLength(1));
    expect(lines()[0]).toContain("Point du matin");
    const others = ["Tri des mails", "Relève", "Disque", "Bilan"];
    for (const other of others) expect(panel()).not.toHaveTextContent(other);
    // Rien n’est perdu : tout est chez Veille, avec la raison.
    await openAgent("veille-fil", "Veille");
    for (const other of others) await waitFor(() => expect(panel()).toHaveTextContent(other));
    for (const reason of ["Jeton expiré", problem, "Module absent"]) expect(panel()).toHaveTextContent(reason);
    expect(panel()).not.toHaveTextContent("Point du matin");
  });

  it("Alfred montre trois automatisations, et toujours celles en échec, même en pause ; le reste est dans Activité", async () => {
    automations = [
      automation("a", "Une", { nextRunAt: inMinutes(1) }),
      automation("b", "Deux", { nextRunAt: inMinutes(2) }),
      automation("c", "Trois", { nextRunAt: inMinutes(3) }),
      automation("d", "Quatre", { nextRunAt: inMinutes(4) }),
      automation("e", "Cassée", { nextRunAt: inMinutes(5), lastStatus: "error", lastError: "Jeton expiré" }),
      automation("p", "Pause", { status: "paused", enabled: false }),
      automation("q", "Pause cassée", { status: "paused", enabled: false, problem: "module absent" }),
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    await waitFor(() => expect(lines().length).toBeGreaterThan(4));
    const names = lines().map((text) => /Pause cassée|Une|Deux|Trois|Quatre|Cassée|Pause/.exec(text)?.[0]);
    expect(names).toEqual(["Une", "Deux", "Trois", "Cassée", "Pause cassée"]);
    fireEvent.click(inPanel().getByRole("button", { name: /Tout voir/ }));
    expect(useShell.getState().view).toEqual({ kind: "activity" });
  });

  it("une automatisation arrêtée dit pourquoi et ne propose pas de la lancer (A-36)", async () => {
    const problem = "Elle lance un agent directement. Elle doit passer par un script.";
    automations = [automation("tri", "Tri du soir", { status: "invalid", stopped: true, problem })];
    render(<Page />);
    await findConversationTitle("Alfred");
    await waitFor(() => expect(panel()).toHaveTextContent(problem));
    expect(inPanel().queryByRole("button", { name: /Lancer maintenant/ })).toBeNull();
  });

  it("un autre agent ne suit que son travail (A-27)", async () => {
    const steps = (agent: object) => ({
      action: {
        kind: "steps",
        steps: [
          { function: "mail/lire", input: {} },
          { agent: { instruction: "Réponds.", maxMinutes: 5, ...agent }, input: {} },
        ],
      },
    });
    automations = [
      automation("mails", "Mails importants", { ...steps({ id: "veille" }), owner: "veille" }),
      automation("tri", "Tri du soir", steps({})),
      automation("tickets", "Tickets", { owner: "veille", trigger: { kind: "webhook" }, nextRunAt: null }),
      automation("releve", "Relève", {
        owner: "veille",
        running: true,
        lastRunAt: inMinutes(-1),
        lastTrigger: "planning",
      }),
    ];
    panels.veille = {
      exchanges: {
        items: [
          {
            id: "m1",
            kind: "missionReceived",
            peerName: "Alfred",
            text: "Chercher le devis",
            status: "waiting",
            at: NOW,
          },
          { id: "m2", kind: "missionReceived", peerName: "Alfred", text: "Mission finie", status: "success", at: NOW },
        ],
      },
    };
    waiting = [{ id: "q1", conversation: "alfred", question: "Pour Alfred ?" }];
    render(<Page />);
    await findConversationTitle("Alfred");
    await openAgent("veille-fil", "Veille");
    await waitFor(() => expect(panel()).toHaveTextContent("Mails importants"));
    await waitFor(() => expect(panel()).toHaveTextContent("Chercher le devis"));
    expect(await line(/Chercher le devis/)).toHaveTextContent("En attente");
    expect(lines()[0]).toMatch(/Relève.*planning/);
    expect(await line(/^Tickets/)).toBeInTheDocument();
    for (const other of ["Tri du soir", "Mission finie", "Pour Alfred ?"]) expect(panel()).not.toHaveTextContent(other);
    fireEvent.click(inPanel().getByRole("button", { name: "Arrêter Relève" }));
    await waitFor(() => expect(calls("automations.stop")).toEqual([{ id: "releve" }]));
    fireEvent.click(inPanel().getByRole("button", { name: /Lancer maintenant.*Mails importants/ }));
    await waitFor(() => expect(calls("automations.runNow")).toHaveLength(1));
    // Son titre ouvre ses passages, d’où « Reprendre avec » (A-31).
    fireEvent.click(inPanel().getByRole("button", { name: /^Tickets/ }));
    expect(useActivityView.getState()).toMatchObject({ tab: "history", history: { subject: "tickets" } });
  });

  it("les fichiers de la dernière demande sont en vignettes, et s’ouvrent à droite ; la suivante les retire", async () => {
    const [first] = database.alfred!.turns;
    database.alfred!.turns = [
      { ...first!, items: [{ kind: "message", id: "m1", content: "Fait : `ancienne.png`." }] },
      { ...first!, id: "t2", items: [{ kind: "message", id: "m2", content: "Fait : `ventes.xlsx` et `devis.pdf`." }] },
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    const files = await inPanel().findByRole("list", { name: "Fichiers produits" });
    expect(
      within(files)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["devis.pdf", "ventes.xlsx"]);
    fireEvent.click(within(files).getByRole("button", { name: "ventes.xlsx" }));
    // L’onglet montre le fichier, sans répéter son nom.
    fireEvent.click(await inPanel().findByRole("button", { name: "Ouvrir" }));
    await waitFor(() => expect(calls("files.open")).toEqual([{ path: "ventes.xlsx", base: "/espace" }]));
    const next = { ...first!, id: "t3", items: [], status: "running" as const, endedAt: undefined };
    act(() =>
      useAgents.setState((state) => {
        const alfred = state.loaded.alfred!;
        return { loaded: { ...state.loaded, alfred: { ...alfred, turns: [...alfred.turns, next] } } };
      }),
    );
    // L’onglet ouvert reste ; le suivi, lui, n’a plus ces fichiers.
    expect(inPanel().getByRole("button", { name: "Ouvrir" })).toBeInTheDocument();
    expect(useAgents.getState().loaded.alfred?.views?.map((view) => view.title)).toEqual(["ventes.xlsx"]);
    act(() => useAgents.getState().update("alfred", { views: [], tab: undefined }));
    expect(await inPanel().findByText(/^Rien pour l.instant$/)).toBeInTheDocument();
    expect(inPanel().queryByRole("list", { name: "Fichiers produits" })).toBeNull();
  });

  it("la fiche d’Alfred : « Disponible » quand seul un agent travaille, « Au travail » quand il parle (AP-115)", async () => {
    const task = (conversation: string) => ({ conversation, title: "Tri", step: "Lit", startedAt: NOW - 9_000 });
    workers = [{ id: "veille", name: "Veille", tasks: [task("veille-fil")] }];
    render(<Page />);
    await findConversationTitle("Alfred");
    act(() => toggleAgentProfile());
    expect(await inPanel().findByText("Disponible")).toBeInTheDocument();
    expect(inPanel().queryByText("Au travail")).toBeNull();
    act(() =>
      useAgents.setState((state) => ({
        headers: state.headers.map((header) =>
          header.id === "alfred" ? { ...header, lastStatus: "running" as const } : header,
        ),
      })),
    );
    expect(await inPanel().findByText("Au travail")).toBeInTheDocument();
  });

  it("un fichier part seul après 24 h, sans rien relire", async () => {
    const [first] = database.alfred!.turns;
    const endedAt = Date.now() - FILES_KEPT_MS + 60_000;
    database.alfred!.turns = [
      { ...first!, endedAt, items: [{ kind: "message", id: "m1", content: "Fait : `devis.pdf`." }] },
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    expect(await inPanel().findByRole("button", { name: "devis.pdf" })).toBeInTheDocument();
    const before = native.invoke.mock.calls.length;
    // La minute suivante, l’heure a passé : personne n’a rien fait.
    act(nextMinute);
    expect(inPanel().getByRole("button", { name: "devis.pdf" })).toBeInTheDocument();
    const clock = vi.spyOn(Date, "now").mockReturnValue(endedAt + FILES_KEPT_MS);
    act(nextMinute);
    clock.mockRestore();
    await waitFor(() => expect(inPanel().queryByRole("button", { name: "devis.pdf" })).toBeNull());
    expect(native.invoke.mock.calls.slice(before).filter(([name]) => String(name).startsWith("files."))).toEqual([]);
    // Il reste dans le fil.
    expect(useAgents.getState().loaded.alfred?.turns[0]?.items).toHaveLength(1);
  });

  it("rien : une phrase ; aucun agent, Builder compris, ne lit Git", async () => {
    automations = [automation("matin", "Point du matin")];
    render(<Page />);
    await findConversationTitle("Alfred");
    await waitFor(() => expect(panel()).toHaveTextContent("Point du matin"));
    await openAgent("builder", "Builder");
    expect(await inPanel().findByText(/^Rien pour l.instant$/)).toBeInTheDocument();
    expect(panel()).not.toHaveTextContent("Point du matin");
    expect(calls("agentWorkspace.gitSummary")).toEqual([]);
  });

  it("une panne se dit, avec sa raison et « Réessayer » ; le reste s’affiche", async () => {
    panels.alfred = { ...alfredData, exchanges: { error: "base de l’espace illisible" } };
    automations = [automation("matin", "Point du matin")];
    render(<Page />);
    await findConversationTitle("Alfred");
    const alert = await inPanel().findByRole("alert");
    expect(alert).toHaveTextContent("Travaux non lus");
    expect(alert).toHaveTextContent("base de l’espace illisible");
    await waitFor(() => expect(panel()).toHaveTextContent("Point du matin"));
    panels.alfred = alfredData;
    fireEvent.click(within(alert).getByRole("button", { name: "Réessayer" }));
    await waitFor(() => expect(inPanel().queryByRole("alert")).toBeNull());
  });

  it("des automatisations illisibles ne sont pas une liste vide", async () => {
    refuse("automations.list", "fichier abîmé");
    render(<Page />);
    await findConversationTitle("Alfred");
    const alert = await inPanel().findByRole("alert");
    expect(alert).toHaveTextContent("Automatisations non lues");
    expect(alert).toHaveTextContent("fichier abîmé");
    expect(panel()).not.toHaveTextContent(/Rien pour l.instant/);
  });

  it("un cœur qui ne répond jamais : le suivi dit sa lecture, puis montre ce qui arrive ; la fiche s’affiche", async () => {
    panelHang = true;
    render(<Page />);
    await findConversationTitle("Alfred");
    expect(await inPanel().findByText("Chargement…")).toBeInTheDocument();
    expect(panel()).not.toHaveTextContent(/Rien pour l.instant/);
    const profile = await openProfile("Alfred");
    expect(profile).toHaveTextContent("Claude Code");
    expect(profile).toHaveTextContent("Accès complet");
  });
});

describe("fiche d’un agent, ouverte par le bouton à côté du nom", () => {
  beforeEach(() => {
    Object.assign(veille, { instructions: "- Jamais d’envoi sans accord.\n- Réponds court." });
    automations = [
      automation("releve", "Relever les mails", { owner: "veille", trigger: { kind: "cron", cron: "0 8 * * 1-5" } }),
      automation("pause", "Bilan", { owner: "veille", status: "paused", enabled: false }),
    ];
    panels.veille = {
      notebook: alfredData.notebook,
      activity: alfredData.activity,
      exchanges: {
        items: [
          {
            id: "m1",
            kind: "missionReceived",
            peerName: "Alfred",
            text: "Chercher le devis",
            status: "running",
            at: NOW,
          },
          { id: "m2", kind: "missionReceived", peerName: "Alfred", text: "Trier la boîte", status: "failed", at: NOW },
        ],
      },
    };
  });

  const openVeille = async () => {
    render(<Page />);
    await findConversationTitle("Alfred");
    await openAgent("veille-fil", "Veille");
    const profile = await openProfile("Veille");
    await waitFor(() => expect(profile).toHaveTextContent("Relever les mails"));
    await waitFor(() => expect(profile).toHaveTextContent("Paul préfère un appel."));
    return profile;
  };

  it("dit qui il est et comment il travaille ; ses échanges passés en bas ; aucun chiffre d’activité", async () => {
    const profile = await openVeille();
    expect(profile).toHaveTextContent("Disponible");
    expect(profile).toHaveTextContent(veille.mission);
    expect(within(profile).getByRole("slider", { name: /Relever les mails/ })).toBeInTheDocument();
    expect(profile).toHaveTextContent("lun. – ven.");
    expect(profile).toHaveTextContent("En pause");
    for (const tag of ["gog", "atls", "Factures", "Claude Code"])
      expect(within(profile).getByRole("button", { name: new RegExp(tag) })).toBeInTheDocument();
    expect(within(profile).getByRole("list", { name: "Règles" })).toHaveTextContent("Jamais d’envoi sans accord.");
    const sections = within(profile).getAllByRole("heading", { level: 3 });
    expect(sections.map((heading) => heading.textContent)).toEqual(["Mémoire", "Échanges passés"]);
    const past = within(profile).getByRole("list", { name: "Échanges passés" });
    expect(past).toHaveTextContent("Trier la boîte");
    expect(past).toHaveTextContent("Mission de Alfred · Échec");
    expect(past).not.toHaveTextContent("Chercher le devis");
    expect(profile).not.toHaveTextContent(/Jetons|46 tours/);
    expect(profile).not.toHaveTextContent(/[Dd]emande avant/);
  });

  it("chaque réglage part seul ; les autres champs ne sont pas envoyés", async () => {
    const profile = await openVeille();
    fireEvent.click(within(profile).getByRole("button", { name: /^gog/ }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Retirer" }));
    await waitFor(() => expect(calls("roster.save")).toEqual([{ id: "veille", existing: true, skills: ["atls"] }]));
    expect(within(profile).queryByRole("button", { name: /^gog/ })).toBeNull();
  });

  it("un réglage refusé revient, et le dit", async () => {
    refuse("roster.save", "fiche verrouillée");
    const profile = await openVeille();
    fireEvent.click(within(profile).getByRole("button", { name: /^gog/ }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Retirer" }));
    await waitFor(() =>
      expect(useNotifications.getState().items[0]).toMatchObject({
        title: "Réglage non enregistré",
        description: "fiche verrouillée",
      }),
    );
    expect(within(profile).getByRole("button", { name: /^gog/ })).toBeInTheDocument();
  });

  it("changer de harnais change aussi le fil de l’agent, dans une session neuve", async () => {
    useAgents.setState({});
    const profile = await openVeille();
    act(() => useAgents.getState().update("veille-fil", { sessionId: "s1" }));
    fireEvent.click(within(profile).getByRole("button", { name: /^Claude Code/ }));
    fireEvent.click(await screen.findByRole("menuitemradio", { name: "Codex" }));
    await waitFor(() =>
      expect(calls("roster.save")).toEqual([
        { id: "veille", existing: true, provider: "codex", model: null, effort: null },
      ]),
    );
    await waitFor(() => expect(useAgents.getState().loaded["veille-fil"]?.provider).toBe("codex"));
    expect(useAgents.getState().loaded["veille-fil"]?.sessionId).toBeUndefined();
  });

  it("une heure réglée au clavier garde ses jours ; la dernière est enregistrée", async () => {
    const profile = await openVeille();
    const slider = within(profile).getByRole("slider", { name: /Relever les mails/ });
    fireEvent.keyDown(slider, { key: "ArrowRight" });
    fireEvent.keyDown(within(profile).getByRole("slider", { name: /Relever les mails/ }), { key: "ArrowRight" });
    expect(slider).toHaveValue(510);
    await waitFor(() => expect(calls("automations.save")).toHaveLength(2));
    expect(calls("automations.save")[1]).toMatchObject({
      id: "releve",
      name: "Relever les mails",
      enabled: true,
      trigger: { kind: "cron", cron: "30 8 * * 1-5" },
    });
  });

  it("ses dossiers : le principal et les donnés, chacun avec son chemin ; un introuvable le dit", async () => {
    folders = [...folders, { path: "/Volumes/Disque/Plans", label: "Plans", writable: true }];
    const profile = await openVeille();
    await waitFor(() => expect(profile).toHaveTextContent("Plans · Introuvable"));
    fireEvent.click(within(profile).getByRole("button", { name: /^Son dossier/ }));
    const menu = await screen.findByRole("menu");
    expect(menu).toHaveTextContent("/espace");
    expect(within(menu).getByRole("menuitemradio", { name: "Lecture et écriture" })).toBeChecked();
    fireEvent.keyDown(menu, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    fireEvent.click(within(profile).getByRole("button", { name: /^Factures/ }));
    expect(await screen.findByRole("menu")).toHaveTextContent("/Users/moi/Documents/Factures");
  });

  it("« Repartir à neuf » demande une session neuve au prochain message", async () => {
    const profile = await openVeille();
    expect(within(profile).getByRole("meter", { name: "Session" })).toHaveAttribute(
      "aria-valuetext",
      expect.stringContaining("1 tour"),
    );
    fireEvent.click(within(profile).getByRole("button", { name: "Repartir à neuf" }));
    await waitFor(() =>
      expect(useAgents.getState().loaded["veille-fil"]?.freshStart?.reason).toBe("Demandé par l’utilisateur"),
    );
    expect(profile).toHaveTextContent("Session neuve au prochain message");
  });

  it("Alfred se lit sans se modifier ; ses autres réglages sont dans Réglages", async () => {
    render(<Page />);
    await findConversationTitle("Alfred");
    const profile = await openProfile("Alfred");
    expect(profile).toHaveTextContent("Accès complet");
    expect(within(profile).queryByRole("button", { name: /Ajouter|Modifier/ })).toBeNull();
    expect(within(profile).getByRole("button", { name: "Tous ses réglages" })).toBeInTheDocument();
  });

  it("carnet et échanges en panne : chacun le dit à sa place", async () => {
    panels.alfred = { notebook: { error: "carnet abîmé" }, exchanges: { error: "base illisible" } };
    render(<Page />);
    await findConversationTitle("Alfred");
    const profile = await openProfile("Alfred");
    await waitFor(() => expect(within(profile).getAllByRole("alert")).toHaveLength(2));
    expect(profile).toHaveTextContent("Carnet non lucarnet abîmé");
    expect(profile).toHaveTextContent("Échanges non lusbase illisible");
  });
});

describe("bac à sable selon harnais, autonomie et système", () => {
  it("dit la clôture ou sa limite", () => {
    expect(sandboxOf("alfred", "claude", "ask", "macos")).toEqual({ state: "open" });
    expect(sandboxOf("veille", "claude", "workspace", "macos")).toEqual({ state: "active" });
    expect(sandboxOf("veille", "claude", "ask", "macos")).toEqual({
      state: "limited",
      reason: "claudeOutsideWorkspace",
    });
    expect(sandboxOf("veille", "codex", "ask", "windows")).toEqual({ state: "limited", reason: "codexWindowsAsk" });
    expect(sandboxOf("veille", "codex", "ask", "macos")).toEqual({ state: "active" });
    expect(sandboxOf("veille", "codex", "auto", "linux")).toEqual({ state: "limited", reason: "codexFullAuto" });
    expect(sandboxOf("veille", "opencode", "auto", "macos")).toEqual({ state: "active" });
    // Windows : le jeton restreint ne sert que dans les modes qui bornent l’écriture (AP-68).
    expect(sandboxOf("veille", "opencode", "workspace", "windows")).toEqual({ state: "active" });
    expect(sandboxOf("veille", "opencode", "ask", "windows")).toEqual({ state: "limited", reason: "codexWindowsAsk" });
  });
});

describe("une fois et selon l’agenda dans la fiche (A-37, A-38)", () => {
  const meeting = (patch: object = {}) =>
    automation("reunion", "Préparer la réunion", {
      trigger: { kind: "calendar", source: "veille/scripts/agenda.ts", minutes: -10, withGuests: true },
      nextRunAt: inMinutes(5),
      nextEvent: { title: "Point projet", start: inMinutes(15) },
      owner: "veille",
      ...patch,
    });
  const later = automation("garage", "Appeler le garage", {
    trigger: { kind: "once", at: inMinutes(3 * 24 * 60) },
    nextRunAt: inMinutes(3 * 24 * 60),
    owner: "veille",
  });
  const past = automation("colis", "Suivre le colis", {
    trigger: { kind: "once", at: inMinutes(-60) },
    status: "done",
    doneAt: inMinutes(-60),
    doneStatus: "dropped",
    nextRunAt: null,
    owner: "veille",
  });

  it("la prochaine d’abord, chez son agent seulement ; les faites repliées, et elles se suppriment", async () => {
    automations = [later, meeting(), past];
    render(<Page />);
    await openAgent("veille-fil", "Veille");
    const profile = within(await openProfile("Veille"));
    const list = within(await profile.findByRole("grid", { name: "Rappels et agenda" }));
    const rows = list.getAllByRole("row").map((row) => row.textContent ?? "");
    expect(rows).toHaveLength(2);
    expect(rows[0]).toMatch(/10\smin avant chaque réunion/);
    expect(rows[0]).toMatch(/Prochaine : .*, avant « Point projet » · Préparer la réunion/);
    expect(rows[1]).toMatch(/^Une fois, .*Appeler le garage$/);
    expect(profile.queryByText("Suivre le colis")).toBeNull();
    fireEvent.click(profile.getByRole("button", { name: "Faites" }));
    const done = within(await profile.findByRole("grid", { name: "Faites" }));
    expect(done.getByRole("row")).toHaveTextContent(/Suivre le colis.*Abandonnée le/);
    expect(calls("automations.list")).toHaveLength(1);
  });

  it("une source en panne se lit sur sa ligne ; Alfred ne montre rien de l’agenda d’un autre", async () => {
    automations = [meeting({ sourceError: "Agenda illisible depuis 9:00", nextRunAt: null, nextEvent: null })];
    render(<Page />);
    await findConversationTitle("Alfred");
    await openProfile("Alfred");
    expect(inPanel().queryByRole("grid", { name: "Rappels et agenda" })).toBeNull();
    await openAgent("veille-fil", "Veille");
    expect(await inPanel().findByText(/Agenda illisible depuis 9:00/)).toBeInTheDocument();
  });
});

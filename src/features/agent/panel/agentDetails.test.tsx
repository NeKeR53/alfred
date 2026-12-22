/**
 * Panneau de droite d’un agent (AP-17), un condensé : mission, travaux en cours, automatisations, puis le reste en lignes
 * à déplier. Sujet vide absent, dépli gardé, aucun point ni pastille d’état, Builder avec ses modifications ouvertes,
 * jetons seulement fiables, panne dite à sa place même repliée, service muet.
 */
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Snapshot } from "../../../lib/types";
import { forgetDomainStores } from "../../../shell/domainStore";
import { useNotifications } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { builtInAgents } from "../../roster/store";
import { ConversationTracking } from "../AgentPage";
import type { Conversation } from "../model";
import { findConversationTitle, MainAgentPage, render } from "../socle.test-helper";
import { useAgents } from "../store";
import { sandboxOf } from "./agentPanelData";
import { useAgentPreferences } from "./agentPreferences";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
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
  withoutAsking: ["espace"],
  capabilities: ["memory"],
  triggers: ["releve"],
  builtIn: false,
  status: "valid",
  createdBy: "user",
  available: true,
  memorySource: "agent:veille",
};
/** Permissions de la fiche de Veille, propres à un test. */
let veilleFree = veille.withoutAsking;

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
let automations: unknown[];
let creator: boolean;

beforeEach(() => {
  veilleFree = veille.withoutAsking;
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
  automations = [];
  creator = true;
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
      case "agentWorkspace.gitSummary":
        return {
          root: "/espace",
          files: [{ path: "a.txt", state: "modifié" }],
          additions: 3,
          deletions: 1,
          truncated: false,
        };
      case "roster.list":
        return {
          agents: [
            ...builtInAgents().map((agent) => ({ ...agent, available: true })),
            { ...veille, withoutAsking: veilleFree },
          ],
          creator,
        };
      case "roster.folders.list":
        return [{ path: "/Users/moi/Documents/Factures", label: "Factures", writable: false }];
      case "roster.panel": {
        if (panelHang) return new Promise(() => undefined);
        const agent = String(args.agent);
        return {
          agent,
          exchanges: { items: [] },
          notebook: { notes: 0 },
          activity: { days: 7, turns: 0, errors: 0, workMs: 0, tokens: null },
          activities: { activities, shown: true },
          ...((panels[agent] as object | undefined) ?? {}),
        };
      }
      case "pill.state":
        return { phase: { kind: "closed" }, question: null, pending: 0, preview: null, shortcut: "", waiting };
      case "automations.list":
        return { automations, functions: [], baseUrl: null };
      case "automations.report":
        return {
          automation: args.id,
          name: "Tickets depuis les mails",
          owner: "veille",
          ownerName: "Veille",
          report: 7,
          at: new Date(NOW).toISOString(),
          status: "ok",
          text: "Passage de l’automatisation « Tickets depuis les mails » : réussi.",
        };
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
const regionNames = () =>
  within(panel())
    .getAllByRole("region")
    .map(
      (region) =>
        region.getAttribute("aria-label") ??
        document.getElementById(region.getAttribute("aria-labelledby") ?? "")?.textContent ??
        "",
    );
const region = (name: string | RegExp) => within(panel()).findByRole("region", { name });
/** Les lignes du reste, dans l’ordre : sujet et résumé. */
const topics = () =>
  within(within(panel()).getByRole("list", { name: /^Plus sur/ }))
    .getAllByRole("button")
    .filter((button) => button.hasAttribute("aria-expanded"))
    .map((button) => button.textContent);
const topic = (name: RegExp) => within(panel()).findByRole("button", { name });
/** Déplie un sujet du reste, puis donne son contenu. */
const unfold = async (name: string) => {
  const row = await topic(new RegExp(`^${name}`));
  if (row.getAttribute("aria-expanded") !== "true") fireEvent.click(row);
  return region(name);
};

async function openAgent(id: string, title: string) {
  await act(() => useAgents.getState().open(id));
  await findConversationTitle(title);
}

describe("panneau d’un agent (AP-17)", () => {
  it("Alfred : l’en-tête et sa mission, les travaux, les automatisations, puis le reste, dans l’ordre", async () => {
    panels.alfred = alfredData;
    waiting = [{ id: "q1", conversation: "alfred", question: "Quel projet Jira ?" }];
    activities = [
      {
        id: "a1",
        kind: "work",
        label: "Je relis les nouveaux tickets",
        source: "Alfred",
        startedAt: NOW - 5_000,
        stoppable: true,
        open: { kind: "conversation", target: "alfred" },
      },
    ];
    automations = [
      {
        id: "matin",
        name: "Point du matin",
        action: { kind: "agent", instruction: "Fais le point.", maxMinutes: 10 },
        summary: "agent",
        trigger: { kind: "cron", cron: "0 8 * * *" },
        enabled: true,
        status: "active",
        problem: null,
        createdBy: "user",
        running: false,
        lastRunAt: new Date(NOW - 3_600_000).toISOString(),
        lastStatus: "error",
        lastError: "Le service n’a pas répondu.",
        lastTrigger: null,
        lastConversation: null,
        nextRunAt: new Date(NOW + 3_600_000).toISOString(),
        scriptFile: null,
        url: null,
      },
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    await waitFor(() => expect(topics()).toContain("Mémoire14 notes"));
    await waitFor(async () => expect(await region("Automatisations")).toHaveTextContent("Point du matin"));
    expect(regionNames()).toEqual(["Alfred", "Travaux en cours", "Automatisations"]);
    expect(topics()).toEqual([
      "Mémoire14 notes",
      "Activité sur 7 jours46 tours",
      expect.stringMatching(/^Session\d+ %$/),
      "AccèsDemander hors de ses dossiers",
    ]);
    const identity = await region("Alfred");
    expect(identity).toHaveTextContent("Claude Code");
    expect(within(identity).getByRole("button", { name: "Fiche" })).toBeInTheDocument();
    expect(within(identity).getByRole("meter", { name: "Session" })).toHaveAttribute(
      "aria-valuetext",
      expect.stringContaining("1 tour"),
    );
    // L’état se dit en mots : une question l’emporte sur le travail en cours.
    expect(identity).toHaveTextContent("Vous attend");
    const now = await region("Travaux en cours");
    expect(now).toHaveTextContent("Quel projet Jira ?Vous attend dans la pastille");
    // « Voir » ramène la carte dans la pastille ; « Retirer la question » l’enlève.
    fireEvent.click(within(now).getAllByRole("button", { name: /Voir/ })[0]!);
    expect(native.invoke).toHaveBeenCalledWith("pill.reveal", { question: "q1" });
    fireEvent.click(within(now).getByRole("button", { name: /^Quel projet Jira/ }));
    fireEvent.click(within(now).getByRole("button", { name: "Retirer la question" }));
    expect(native.invoke).toHaveBeenCalledWith("pill.forget", { question: "q1" });
    expect(now).toHaveTextContent("Je relis les nouveaux tickets");
    expect(within(now).getByRole("button", { name: /Arrêter/ })).toBeInTheDocument();
    // Une mission confiée à un autre agent se suit chez lui : elle n’est pas un travail d’Alfred.
    expect(now).not.toHaveTextContent("Trier les mails de la semaine.");
    const triggers = await region("Automatisations");
    expect(triggers).toHaveTextContent("Point du matin");
    // L’échec se lit sans déplier la ligne.
    expect(triggers).toHaveTextContent("Échec");
    expect(triggers).toHaveTextContent("Le service n’a pas répondu.");
    const activity = await unfold("Activité sur 7 jours");
    expect(activity).toHaveTextContent("46");
    expect(activity).toHaveTextContent("Jetons");
    const access = await unfold("Accès");
    expect(access).toHaveTextContent("Accès complet");
    expect(access).toHaveTextContent("Demande avant d’agir");
    expect(await unfold("Mémoire")).toHaveTextContent("Paul préfère un appel.");
    // L’état se dit en mots (D-706) : ni point ni pastille de couleur.
    expect(panel().querySelector("[data-section-indicator]")).toBeNull();
    expect(panel().querySelector(".socle-badge")).toBeNull();
  });

  it("ni conversations passées ni dossier de travail : l’agent n’a qu’une conversation, la sienne (AP-42)", async () => {
    render(<Page />);
    await findConversationTitle("Alfred");
    expect(regionNames()).not.toContain("Conversations");
    expect(panel()).not.toHaveTextContent("Factures de novembre");
    expect(topics().join()).not.toContain("Modifications et dossier");
  });

  it("un sujet vide n’est pas montré ; les jetons absents si le chiffre n’est pas fiable", async () => {
    panels.veille = { activity: { days: 7, turns: 3, errors: 0, workMs: 60_000, tokens: null } };
    render(<Page />);
    await findConversationTitle("Alfred");
    await openAgent("veille-fil", "Veille");
    const activity = await unfold("Activité sur 7 jours");
    expect(activity).toHaveTextContent("Tours");
    expect(activity).not.toHaveTextContent("Jetons");
    for (const absent of ["Missions et échanges", "Mémoire"]) expect(topics().join("|")).not.toContain(absent);
    expect(regionNames()).not.toContain("Conversations");
    // Fiche : harnais, modèle, bac à sable de Claude en « Écrire dans son dossier », accès de sa fiche.
    expect(await region("Veille")).toHaveTextContent("Claude Code · sonnet");
    // Après une réponse : la version que Claude Code a déclaré avoir lancée.
    act(() =>
      useAgents.getState().update("veille-fil", {
        launched: { provider: "claude", asked: "sonnet", model: "claude-sonnet-5-6" },
        model: "sonnet",
      }),
    );
    await waitFor(() => expect(panel()).toHaveTextContent("Claude Code · claude-sonnet-5-6"));
    expect(await region("Veille")).toHaveTextContent(veille.mission);
    const access = await unfold("Accès");
    expect(access).toHaveTextContent("gog");
    await waitFor(() => expect(access).toHaveTextContent("Factures (lecture)"));
    expect(access).toHaveTextContent("Demande avant d’agir");
  });

  it.each([
    [["brouillon"], "Crée des brouillons sans demander, demande avant d’envoyer"],
    [["exterieur"], "Agit sans demander"],
  ])("ce que la fiche permet chez un service : %j (AP-31)", async (free, services) => {
    veilleFree = free;
    render(<Page />);
    await findConversationTitle("Alfred");
    await openAgent("veille-fil", "Veille");
    expect(await unfold("Accès")).toHaveTextContent(services);
    expect(await region("Accès")).not.toHaveTextContent("Demande avant d’agir");
  });

  it("une automatisation dont l’étape agent vise l’agent compte parmi ses déclencheurs (A-21)", async () => {
    const stepAutomation = (id: string, name: string, agent: Record<string, unknown>) => ({
      id,
      name,
      action: {
        kind: "steps",
        steps: [
          { function: "mail/lire", input: {} },
          { agent: { instruction: "Réponds.", maxMinutes: 5, ...agent }, input: {}, when: "$prev.important == true" },
        ],
      },
      summary: "",
      trigger: { kind: "cron", cron: "*/10 * * * *" },
      enabled: true,
      status: "active",
      problem: null,
      createdBy: "user",
      running: false,
      lastRunAt: null,
      lastStatus: "ok",
      lastError: null,
      lastTrigger: null,
      lastConversation: null,
      nextRunAt: new Date(NOW + 600_000).toISOString(),
      scriptFile: null,
      url: null,
    });
    automations = [
      stepAutomation("mails", "Mails importants", { id: "veille" }),
      stepAutomation("tri", "Tri du soir", {}),
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    await waitFor(async () => expect(await region("Automatisations")).toHaveTextContent("Tri du soir"));
    // Alfred : l’étape sans agent nommé est la sienne.
    const ofAlfred = await region("Automatisations");
    expect(ofAlfred).toHaveTextContent("Tri du soir");
    expect(ofAlfred).not.toHaveTextContent("Mails importants");
    await openAgent("veille-fil", "Veille");
    await waitFor(async () => expect(await region("Automatisations")).toHaveTextContent("Mails importants"));
    expect(await region("Automatisations")).not.toHaveTextContent("Tri du soir");
  });

  it("les automatisations dont l’agent est responsable sont dans son panneau, avec « Reprendre avec » (A-27, A-31)", async () => {
    automations = [
      {
        id: "tickets",
        name: "Tickets depuis les mails",
        action: { kind: "steps", steps: [{ function: "mail/lire", input: {} }] },
        summary: "fonction mail/lire",
        trigger: { kind: "cron", cron: "*/10 * * * *" },
        enabled: true,
        status: "active",
        problem: null,
        createdBy: "user",
        running: false,
        lastRunAt: new Date(NOW - 600_000).toISOString(),
        lastStatus: "ok",
        lastError: null,
        lastTrigger: null,
        lastConversation: null,
        nextRunAt: null,
        scriptFile: null,
        url: null,
        owner: "veille",
        ownerSet: "veille",
      },
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    await openAgent("veille-fil", "Veille");
    await waitFor(async () => expect(await region("Automatisations")).toHaveTextContent("Tickets depuis les mails"));
    const section = await region("Automatisations");
    // La ligne s’ouvre sur place, le lien « Reprendre avec » est dedans.
    fireEvent.click(within(section).getByRole("button", { name: /Tickets depuis les mails/ }));
    fireEvent.click(await within(section).findByRole("button", { name: "Reprendre avec Veille" }));
    await waitFor(() => expect(native.invoke).toHaveBeenCalledWith("automations.report", { id: "tickets" }));
    await waitFor(() => expect(native.invoke).toHaveBeenCalledWith("automations.seen", { owner: "veille" }));
  });

  it("les automatisations suivent leur prochain passage ; en pause ou sans heure, elles ferment la marche", async () => {
    const at = (id: string, name: string, next: number | null, patch: object = {}) => ({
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
      nextRunAt: next === null ? null : new Date(next).toISOString(),
      scriptFile: null,
      url: null,
      ...patch,
    });
    automations = [
      at("p", "Pause", NOW + 1_000, { status: "paused", enabled: false }),
      at("c", "Trois", NOW + 3 * 86_400_000),
      at("a", "Un", NOW + 60_000),
      at("b", "Deux", NOW + 120_000),
      at("d", "Quatre", NOW + 4 * 86_400_000),
      at("e", "Cinq", NOW + 5 * 86_400_000),
    ];
    render(<Page />);
    await findConversationTitle("Alfred");
    const section = await region("Automatisations");
    const names = () =>
      within(section)
        .queryAllByRole("listitem")
        .map((row) => /Un|Deux|Trois|Quatre|Cinq|Pause/.exec(row.textContent ?? "")?.[0]);
    await waitFor(() => expect(names()).toEqual(["Un", "Deux", "Trois", "Quatre", "Cinq"]));
    fireEvent.click(within(section).getByRole("button", { name: /^Tout voir/ }));
    expect(names()).toEqual(["Un", "Deux", "Trois", "Quatre", "Cinq", "Pause"]);
    expect(section).toHaveTextContent("En pause");
  });

  it("le dépli est gardé ; le dossier et Git ne servent qu’à Builder, ouverts d’office", async () => {
    const gitReads = () => native.invoke.mock.calls.filter(([name]) => name === "agentWorkspace.gitSummary").length;
    const view = render(<Page />);
    await findConversationTitle("Alfred");
    const before = gitReads();
    expect(await unfold("Accès")).toHaveTextContent("Demande avant d’agir");
    // Le panneau se ferme (AppShell le démonte), puis se rouvre : le dépli tient.
    view.unmount();
    render(<Page />);
    await findConversationTitle("Alfred");
    expect(await region("Accès")).toBeInTheDocument();
    fireEvent.click(await topic(/^Accès/));

    await openAgent("builder", "Builder");
    expect(await region("Modifications et dossier")).toHaveTextContent("Dossier de travail");
    await waitFor(() => expect(gitReads()).toBeGreaterThan(before));
    expect(regionNames()).not.toContain("Automatisations");
  });

  it("rien en cours, aucune automatisation : le panneau le dit", async () => {
    render(<Page />);
    await findConversationTitle("Alfred");
    expect(await within(panel()).findByText("Rien en cours.")).toBeInTheDocument();
    expect(await within(panel()).findByText("Aucune automatisation.")).toBeInTheDocument();
    expect(await region("Alfred")).toHaveTextContent("Disponible");
  });

  it("une partie en panne se dit à sa place, même repliée ; les autres s’affichent", async () => {
    panels.alfred = { ...alfredData, exchanges: { error: "base de l’espace illisible" } };
    render(<Page />);
    await findConversationTitle("Alfred");
    const works = await region("Travaux en cours");
    await waitFor(() => expect(works).toHaveTextContent("Section non lue : base de l’espace illisible"));
    expect(works).not.toHaveTextContent("Rien en cours.");
    expect(await topic(/^Missions et échanges/)).toHaveTextContent("Non lu");
    expect(within(await unfold("Missions et échanges")).getByRole("alert")).toBeInTheDocument();
    expect(await topic(/^Mémoire/)).toHaveTextContent("14 notes");
  });

  it("un cœur qui ne répond jamais : le panneau s’affiche quand même, les parties du cœur disent leur lecture", async () => {
    panelHang = true;
    const started = performance.now();
    render(<Page />);
    await findConversationTitle("Alfred");
    expect(await region("Alfred")).toHaveTextContent("Claude Code");
    expect(performance.now() - started).toBeLessThan(5_000);
    expect(await region("Travaux en cours")).toHaveTextContent("Chargement…");
    for (const name of [/^Missions et échanges/, /^Activité sur 7 jours/, /^Mémoire/])
      expect(await topic(name)).toHaveTextContent("Chargement…");
    expect(await unfold("Accès")).toHaveTextContent("Accès complet");
  });

  it("« Repartir à neuf » demande une session neuve au prochain message", async () => {
    render(<Page />);
    await findConversationTitle("Alfred");
    const session = await unfold("Session");
    fireEvent.click(within(session).getByRole("button", { name: "Repartir à neuf" }));
    await waitFor(() =>
      expect(useAgents.getState().loaded.alfred?.freshStart?.reason).toBe("Demandé par l’utilisateur"),
    );
    await waitFor(() => expect(session).toHaveTextContent("Session neuve au prochain message"));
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

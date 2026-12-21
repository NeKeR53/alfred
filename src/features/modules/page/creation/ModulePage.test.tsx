/**
 * Page Création : le tableau des modules faits ici, et la page de création d’un module ouvert à sa place. Les deux
 * s’affichent avec l’espace déjà connu, même quand le cœur ne répond jamais.
 */
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { SocleProvider } from "socle-ui";
import { invoke } from "../../../../lib/native";
import type { ModuleSummary, ResolvedFunction, Snapshot } from "../../../../lib/types";
import { useBuiltInTopBar } from "../../../../shell/builtInTopBar";
import { useShell } from "../../../../shell/store";
import { type ModuleOverview, useModules } from "../../store";
import { useCreatorStatus } from "../creatorStatus";
import ModulesView from "../ModulesView";
import { useModulesDetail, useModulesPage } from "../open";
import { resetModuleFeatures } from "./features";

vi.mock("../../../agent/moduleAgent", async (original) => ({
  ...(await original<typeof import("../../../agent/moduleAgent")>()),
  moduleAgentDefaults: vi.fn(async () => ({
    provider: "claude",
    model: "opus",
    autonomy: "strict",
    imposed: { model: false, autonomy: false },
  })),
}));
vi.mock("../../../agent/drafts", async (original) => ({
  ...(await original<typeof import("../../../agent/drafts")>()),
  setComposerDraft: vi.fn(),
}));

import { setComposerDraft } from "../../../agent/drafts";
import { useAgents } from "../../../agent/store";

function summary(id: string, name: string, extra: Partial<ModuleSummary> = {}): ModuleSummary {
  return {
    id,
    name,
    version: "1.2.0",
    description: "",
    readOnly: false,
    origin: null,
    hidden: false,
    requires: [],
    requiredBy: [],
    pages: 2,
    functions: 1,
    clients: [],
    webhooks: [],
    schedules: [],
    ...extra,
  };
}

const courrier = summary("courrier", "Courrier", {
  clients: [{ id: "outlook", label: "Outlook" }],
  schedules: [{ id: "releve", description: "Relève du courrier", function: "lire", everyMinutes: 15 }],
  webhooks: [{ id: "nouveau", description: "Nouveau message", function: "trier" }],
});

const lire = {
  reference: "courrier/lire",
  module: "courrier",
  id: "lire",
  description: "Lit les nouveaux messages.",
  input: {},
  output: {},
  tool: false,
  missing: false,
  errors: [],
  uses: {},
  runtime: "ts",
  effect: "read",
  tests: [{ name: "boîte", input: {} }],
} as ResolvedFunction;

const overview = (module: string, name: string, extra: Partial<ModuleOverview> = {}) =>
  ({
    module,
    name,
    version: "1.2.0",
    description: "",
    readOnly: false,
    hidden: false,
    origin: { kind: "local", name: null, pinned: false, edited: false },
    setup: { ready: true, left: 0, total: 0 },
    update: null,
    publications: [],
    share: null,
    ...extra,
  }) as ModuleOverview;

beforeEach(() => {
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  useModules.setState({ overview: undefined, error: undefined, updates: [], cli: {} });
  useCreatorStatus.setState({ status: undefined, tests: undefined, testsError: undefined, checks: {} });
  useModulesPage.setState({ tab: "dashboard", opened: null });
  useModulesDetail.setState({ detail: null, open: false });
  resetModuleFeatures();
  const snapshot: Snapshot = {
    path: "/espace",
    name: "Démo",
    accent: null,
    sections: [],
    settingsPages: [],
    modules: [
      courrier,
      summary("notes", "Notes"),
      summary("jira", "Jira", { origin: { marketplace: "equipe", version: "1.0.0", commit: "" } }),
    ],
    functions: [lire],
    bindings: {},
    problems: [],
    templates: [
      {
        reference: "courrier/boite",
        module: "courrier",
        title: "Boîte de réception",
        icon: null,
        description: "Les messages reçus",
        section: "courrier/courrier",
        needs: [],
        perInstance: null,
      },
      {
        reference: "courrier/reunion",
        module: "courrier",
        title: "Réunion",
        icon: null,
        description: "",
        section: "courrier/courrier",
        needs: [],
        perInstance: null,
      },
    ],
  };
  useShell.setState({ snapshot, view: { kind: "modules" } });
});

const show = () =>
  render(
    <SocleProvider>
      <ModulesView />
    </SocleProvider>,
  );

it("le tableau s’affiche tout de suite quand le cœur ne répond jamais : les modules faits ici, sans les installés", async () => {
  show();
  const grid = await screen.findByRole("grid", { name: "Modules développés ici" }, { timeout: 5000 });
  expect(within(grid).getByRole("row", { name: /Courrier/ })).toBeInTheDocument();
  expect(within(grid).getByRole("row", { name: /Notes/ })).toBeInTheDocument();
  expect(within(grid).queryByRole("row", { name: /Jira/ })).not.toBeInTheDocument();
  // Aucune action dans les lignes : ni bouton à texte, ni menu au survol.
  expect(within(grid).queryByRole("button", { name: /Publier|Ouvrir|Installer/ })).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Publier des modules/ })).not.toBeInTheDocument();
  // Sous la barre du haut : pas de titre répété, pas de pied qui compte, Actualiser remis à la barre du haut.
  expect(screen.queryByRole("heading", { name: "Modules développés ici" })).not.toBeInTheDocument();
  expect(screen.queryByText(/^\d+ modules?$/)).not.toBeInTheDocument();
  expect(useBuiltInTopBar.getState().actions?.map((action) => action.kind)).toEqual(["refresh"]);
});

it("le tableau dit l’état de publication et le marketplace de chaque module", async () => {
  useModules.setState({
    overview: [
      overview("courrier", "Courrier", {
        publications: [{ marketplaceName: "Équipe", version: "1.2.0", modified: true }],
      }),
      overview("notes", "Notes", { publications: [{ marketplaceName: "Perso", version: "1.2.0", modified: false }] }),
      overview("jira", "Jira", { origin: { kind: "marketplace", name: "Équipe", pinned: false, edited: false } }),
    ],
  });
  show();
  const grid = await screen.findByRole("grid", { name: "Modules développés ici" }, { timeout: 5000 });
  expect(within(grid).getByRole("row", { name: /Courrier/ }).textContent).toMatch(
    /Courrier.*1\.2\.0.*Modifié depuis la publication.*Équipe/,
  );
  expect(within(grid).getByRole("row", { name: /Notes/ }).textContent).toMatch(/À jour.*Perso/);
});

it("la page d’un module s’affiche tout de suite quand la fiche des modules ne répond jamais", async () => {
  useModulesPage.setState({ opened: "courrier" });
  show();
  expect(await screen.findByRole("heading", { level: 1, name: "Courrier" }, { timeout: 5000 })).toBeVisible();
  // Rien ne va au panneau de détail : la page prend la place du tableau.
  expect(useModulesDetail.getState().detail).toBeNull();
  for (const title of ["Pages", "Fonctions", "Automatisations", "Fonctionnalités", "Version et publication"])
    expect(screen.getByRole("heading", { name: title })).toBeInTheDocument();

  // Pages : la liste de ses pages, sans leur rangement ni « Ajouter une page ».
  const pages = screen.getByRole("grid", { name: "Pages du module" });
  expect(within(pages).getByText("Boîte de réception")).toBeInTheDocument();
  expect(within(pages).getByText("Réunion")).toBeInTheDocument();
  expect(screen.queryByText(/Ajouter une page|Renommer/)).not.toBeInTheDocument();

  // Fonctions : à quoi elle sert, son accès ; sa vérification attend les tests.
  const functions = screen.getByRole("grid", { name: "Fonctions du module" });
  expect(within(functions).getByRole("row", { name: /lire/ }).textContent).toMatch(
    /Lit les nouveaux messages\..*Lecture.*Lecture…/,
  );

  // Automatisations : ce que le module lance de lui-même, comme une définition.
  const automations = screen.getByRole("grid", { name: "Automatisations du module" });
  expect(within(automations).getByRole("row", { name: /Relève du courrier/ }).textContent).toMatch(/15 min/);
  expect(within(automations).getByRole("row", { name: /Nouveau message/ }).textContent).toMatch(/webhook/);

  // Fonctionnalités : ce que l’espace sait déjà (ses services) ; le reste attend la lecture du module, sans « + ».
  const features = screen.getByRole("grid", { name: "Fonctionnalités d’Alfred" });
  expect(within(features).getByRole("row", { name: /Services en ligne/ }).textContent).toMatch(/Outlook/);
  expect(within(features).getByRole("row", { name: /Recherche par le sens/ }).textContent).toMatch(
    /Lecture du module…/,
  );
  expect(within(features).queryByRole("button", { name: /^Ajouter :/ })).not.toBeInTheDocument();
  // La version attend la fiche des modules, sans dire « pas publié » à tort.
  expect(screen.queryByText("Ce module n’est publié sur aucun marketplace.")).not.toBeInTheDocument();
});

it("un clic sur un module ouvre sa page ; « Modules » ramène au tableau", async () => {
  const user = userEvent.setup();
  show();
  const grid = await screen.findByRole("grid", { name: "Modules développés ici" }, { timeout: 5000 });
  await user.click(within(grid).getByRole("row", { name: /Courrier/ }));
  expect(await screen.findByRole("heading", { level: 1, name: "Courrier" }, { timeout: 5000 })).toBeVisible();
  await user.click(screen.getByRole("button", { name: /Modules/ }));
  expect(await screen.findByRole("grid", { name: "Modules développés ici" }, { timeout: 5000 })).toBeVisible();
});

it("la page dit où le module est publié et ce qui a changé depuis", async () => {
  useModules.setState({
    overview: [
      overview("courrier", "Courrier", {
        publications: [{ marketplaceName: "Équipe", version: "1.1.0", modified: true }],
      }),
    ],
  });
  useCreatorStatus.setState({
    status: {
      modules: [
        {
          module: "courrier",
          publications: [{ source: "equipe", version: "1.1.0", changedFiles: ["pages/boite.tsx"] }],
          git: null,
        },
      ],
      git: null,
    },
  });
  useModulesPage.setState({ opened: "courrier" });
  show();
  expect(await screen.findByText("Publié sur Équipe", undefined, { timeout: 5000 })).toBeVisible();
  const publications = screen.getByRole("grid", { name: "Publications du module" });
  expect(within(publications).getByRole("row", { name: /Équipe/ }).textContent).toMatch(
    /1\.1\.0.*Modifié depuis la publication/,
  );
  expect(within(screen.getByRole("grid", { name: "Fichiers modifiés" })).getByText("pages/boite.tsx")).toBeVisible();
  expect(screen.getByRole("button", { name: "Publier" })).toBeVisible();
});

/** Le cœur répond à la lecture des fonctionnalités ; les autres lectures ne répondent jamais. */
function answerFeatures(features: Record<string, { manifest: string[]; files: string[] }>) {
  vi.mocked(invoke).mockImplementation(((command: string) =>
    command === "modules.features" ? Promise.resolve({ features }) : new Promise(() => {})) as typeof invoke);
}

const featureRow = async (name: RegExp) => {
  const grid = await screen.findByRole("grid", { name: "Fonctionnalités d’Alfred" }, { timeout: 5000 });
  return within(grid).getByRole("row", { name });
};

it("une fonctionnalité utilisée dit comment le module s’en sert et ouvre son réglage", async () => {
  const user = userEvent.setup();
  answerFeatures({ llm: { manifest: ["Résumer les messages"], files: ["pages/Boite.tsx"] } });
  useModulesPage.setState({ opened: "courrier" });
  show();
  await screen.findByText("Résumer les messages", undefined, { timeout: 5000 });
  const llm = await featureRow(/^Modèle de langage/);
  expect(llm.textContent).toMatch(/Résumer les messages/);
  // L’aide « ? » de chaque fonctionnalité.
  expect(within(llm).getByRole("button", { name: "À propos de Modèle de langage" })).toBeInTheDocument();
  await user.click(within(llm).getByRole("button", { name: "Régler : Modèle de langage" }));
  expect(useShell.getState().view).toEqual({ kind: "settings" });

  // L’agent du module se règle ici : harnais, modèle et autorisation imposés.
  useShell.setState({ view: { kind: "modules" } });
  await user.click(
    within(await featureRow(/^Agent du module/)).getByRole("button", { name: "Régler : Agent du module" }),
  );
  expect(await screen.findByRole("dialog", { name: "Agent imposé" })).toBeVisible();
}, 15000);

it("une fonctionnalité non utilisée est discrète et a son « + »", async () => {
  answerFeatures({ llm: { manifest: ["Résumer les messages"], files: [] } });
  useModulesPage.setState({ opened: "courrier" });
  show();
  await screen.findByText("Résumer les messages", undefined, { timeout: 5000 });
  const search = await featureRow(/^Recherche par le sens/);
  expect(search.textContent).toMatch(/Pas utilisé/);
  expect(within(search).getByRole("button", { name: "Ajouter : Recherche par le sens" })).toBeVisible();
  expect(within(search).queryByRole("button", { name: /^Régler/ })).not.toBeInTheDocument();
}, 15000);

it("le « + » ouvre l’agent du module avec la demande préremplie", async () => {
  const user = userEvent.setup();
  const create = vi.fn(() => ({ id: "conversation-1" }));
  const showConversation = vi.fn(async () => {});
  useAgents.setState({ ready: true, create, show: showConversation } as never);
  answerFeatures({});
  useModulesPage.setState({ opened: "courrier" });
  show();
  const memory = await featureRow(/^Mémoire/);
  await user.click(await within(memory).findByRole("button", { name: "Ajouter : Mémoire" }, { timeout: 5000 }));
  await vi.waitFor(() => expect(showConversation).toHaveBeenCalledWith("conversation-1"));
  // Conversation de création (Ctrl+N), pas liée au module : celle-là n’a pas le droit de construire.
  // Construire est le métier de Builder (AP-35).
  expect(create).toHaveBeenCalledWith({ agent: "builder" });
  expect(vi.mocked(setComposerDraft)).toHaveBeenCalledWith("conversation-1", {
    text: expect.stringMatching(
      /^Ajoute au module « Courrier » \(dossier modules\/courrier\) la fonctionnalité « Mémoire » d’Alfred : envoie ce qui compte/,
    ),
  });
}, 15000);

it("une lecture des fonctionnalités en échec le dit, sans « + » ni « Pas utilisé »", async () => {
  vi.mocked(invoke).mockImplementation(((command: string) =>
    command === "modules.features" ? Promise.reject(new Error("disque")) : new Promise(() => {})) as typeof invoke);
  useModulesPage.setState({ opened: "courrier" });
  show();
  const search = await featureRow(/^Recherche par le sens/);
  await vi.waitFor(() => expect(search.textContent).toMatch(/Lecture du code impossible/));
  expect(screen.queryByRole("button", { name: /^Ajouter :/ })).not.toBeInTheDocument();
  expect(await screen.findByRole("button", { name: "Relire" })).toBeVisible();
}, 15000);

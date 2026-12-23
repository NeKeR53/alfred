import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, beforeEach, expect, it, vi } from "vitest";

vi.mock("../../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke, onNativeEvent, pickFile, pickFolder } from "../../../lib/native";
import type { ModuleSummary, ResolvedFunction, Snapshot } from "../../../lib/types";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { useNotifications } from "../../../shell/notifications";
import { SettingsModal } from "../../../shell/SettingsModal";
import { useShell } from "../../../shell/store";
import { useModuleAgentConsents } from "../../agent/moduleAgent";
import { useModuleModels } from "../../agent/moduleModel";
import { useAgents } from "../../agent/store";
import { openModuleSettings, openSettings } from "../../settings/open";
import { loadModulePage, settingsTabs } from "../../settings/tabs";
import type { AiSetupStep } from "../../setup/api";
import { useOnboarding } from "../../setup/Onboarding";
import { renderWithSocle } from "../settingsHarness";
import { type ModuleOverview, useModules } from "../store";
import ModulePage from "./creation/ModulePage";
import { openModules, useModulesPage } from "./open";

/**
 * La page d’un module, dans Réglages › Modules : ce qui l’attend, son agent, ses comptes, ce qu’il peut toucher, l’IA
 * et les programmes qu’il utilise, puis ses interrupteurs, ses données et sa version.
 */
const tabs = settingsTabs;

function summary(id: string, name: string): ModuleSummary {
  return {
    id,
    name,
    version: "1.0.0",
    description: "",
    readOnly: false,
    origin: null,
    hidden: false,
    requires: [],
    requiredBy: [],
    pages: 0,
    functions: 1,
    clients: [],
    webhooks: [],
    schedules: [],
  };
}

function fn(id: string, extra: Partial<ResolvedFunction> = {}): ResolvedFunction {
  return {
    reference: `reunions/${id}`,
    module: "reunions",
    id,
    description: `Fonction ${id}.`,
    input: {},
    output: {},
    tool: false,
    missing: false,
    errors: [],
    uses: {},
    runtime: "python",
    effect: "read",
    ...extra,
  } as ResolvedFunction;
}

const step: AiSetupStep = {
  key: "reunions/ai:transcription",
  module: "reunions",
  capability: "transcription",
  label: "Transcription des réunions",
  help: "",
  optional: false,
  state: "ready",
  via: "recommended",
  provider: "remote",
  model: "whisper-large-v3",
  host: "api.groq.com",
  service: null,
  localReady: false,
  localInstallable: false,
  publisher: null,
  recommended: { mode: "remote", host: "api.groq.com", model: "whisper-large-v3", usable: true },
  general: { provider: "local", host: null, model: null },
  choice: { mode: "auto", baseUrl: "", model: "", hasKey: false },
};

// Le code d’une vue se charge à l’ouverture : ici, le test ne mesure pas le temps de sa compilation.
beforeAll(async () => {
  await loadModulePage();
  await settingsTabs.find((tab) => tab.id === "skills")?.tabs?.[0]?.load?.();
});

beforeEach(() => {
  useShell.setState({ view: { kind: "agent" }, activeTab: {} });
  useModules.setState({ overview: undefined, updates: [], accounts: undefined, cli: {}, failures: {} });
  const snapshot: Snapshot = {
    path: "/espace",
    name: "Démo",
    accent: null,
    sections: [],
    settingsPages: [],
    modules: [summary("reunions", "Réunions"), summary("crm", "CRM")],
    functions: [fn("resumer"), fn("saluer", { skill: "bonjour" })],
    bindings: {},
    problems: [],
  };
  useShell.setState({ snapshot });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    switch (command) {
      case "ai.moduleProviders":
        return { modules: [{ module: "reunions", name: "Réunions", steps: [step], warnings: [] }] };
      case "ai.localModels":
        return { models: [] };
      case "ai.secret.list":
        return {
          models: { remote: [], harness: [] },
          modules: [{ module: "reunions", name: "Réunions", secret: false, declared: false }],
          service: null,
        };
      case "settings.getMany":
        return {};
      case "folders.list":
      case "cli.list":
        return [];
      default:
        throw new Error(`${command} : absent du test`);
    }
  });
});

function renderSettings() {
  const snapshot = useShell.getState().snapshot as Snapshot;
  return renderWithSocle(<SettingsModal tabs={tabs} modules={snapshot.modules} pages={[]} onClose={() => {}} />);
}

it("un module n’a pas de ligne dans le menu : la recherche des Réglages le trouve, et mène à sa page", async () => {
  const user = userEvent.setup();
  openSettings("modules");
  renderSettings();
  const nav = screen.getByRole("navigation", { name: "Rubriques des réglages" });
  expect(within(nav).getAllByText("Modules")).toHaveLength(1);
  expect(within(nav).queryByText("CRM")).not.toBeInTheDocument();
  await user.type(within(nav).getByRole("searchbox"), "crm");
  await user.click(await within(nav).findByRole("button", { name: /CRM/ }));
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:crm");
  expect(screen.getByRole("heading", { level: 1, name: "CRM" })).toBeInTheDocument();
  // La flèche de la barre ramène à la liste des modules.
  const back = screen.getAllByRole("button", { name: "Modules" }).filter((button) => !nav.contains(button));
  expect(back).toHaveLength(1);
  await user.click(back[0]!);
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modules");
});

/** Configuration du module Réunions : un compte à configurer, ou rien. */
function mockSetup(waiting: boolean) {
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command !== "modules.setup") return base(command, args as never);
    const step = { key: "reunions/cloud", module: "reunions", label: "Clever Cloud", optional: false };
    return {
      modules: [
        {
          module: "reunions",
          name: "Réunions",
          ready: !waiting,
          steps: [{ ...step, state: waiting ? "missing" : "ready" }],
          aiSteps: [],
        },
      ],
    };
  });
}

it("la page d’un module ne montre que l’usage : ce qui l’attend, son agent, l’IA qu’il utilise, ce qu’il touche", async () => {
  const user = userEvent.setup();
  mockSetup(true);
  openModuleSettings("reunions");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:reunions");
  renderSettings();
  const nav = screen.getByRole("navigation", { name: "Rubriques des réglages" });
  // Sa page est dans « Modules » : le menu marque cette rubrique, la barre du haut nomme le module.
  expect(within(nav).getByText("Modules").closest("[aria-current]")).toHaveAttribute("aria-current", "page");
  expect(screen.getByRole("heading", { level: 1, name: "Réunions" })).toBeInTheDocument();

  expect(await screen.findByRole("switch", { name: "Ses données sont secrètes" })).toBeInTheDocument();
  expect(await screen.findByRole("heading", { name: "L’IA qu’il utilise" })).toBeInTheDocument();
  expect(await screen.findByText("Transcription des réunions")).toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Ce qu’il peut toucher" })).toBeInTheDocument();

  // Rien de ce qui sert à fabriquer le module : ni fonctions, ni skill, ni pages.
  expect(screen.queryByText("Skill bonjour")).not.toBeInTheDocument();
  expect(screen.queryByText("resumer")).not.toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "Pages" })).not.toBeInTheDocument();

  // Ce qui manque vient avant tout le reste, et s’ouvre à son étape.
  const agent = screen.getByRole("heading", { name: "Son agent" });
  const start = await screen.findByRole("button", { name: /Faire/ });
  expect(screen.getByText("Relier Clever Cloud")).toBeInTheDocument();
  expect(start.compareDocumentPosition(agent) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await user.click(start);
  expect(useOnboarding.getState()).toMatchObject({ module: "reunions", start: "resume", step: "reunions/cloud" });
});

it("tout est prêt : rien ne l’attend, et « Refaire la mise en route » reprend le parcours du début", async () => {
  const user = userEvent.setup();
  mockSetup(false);
  openModuleSettings("reunions");
  renderSettings();
  expect(await screen.findByRole("switch", { name: "Ses données sont secrètes" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Faire/ })).toBeNull();
  await user.click(screen.getByRole("button", { name: "Refaire la mise en route" }));
  expect(useOnboarding.getState()).toMatchObject({ module: "reunions", start: "first" });
});

it("un module sans IA ni programme n’en montre pas la partie", async () => {
  openModuleSettings("crm");
  renderSettings();
  expect(await screen.findByRole("switch", { name: "Ses données sont secrètes" })).toBeInTheDocument();
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.list", { module: "crm" }));
  expect(screen.queryByRole("heading", { name: "L’IA qu’il utilise" })).toBeNull();
  expect(screen.queryByRole("heading", { name: "Les programmes qu’il lance" })).toBeNull();
});

it("un module importé se met à jour seul ou garde sa version, passe à la suivante et se retire", async () => {
  const user = userEvent.setup();
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "updatePolicy.set") return { marketplaces: {}, modules: {}, skills: {} };
    return base(command, args as never);
  });
  useModules.setState({
    overview: [
      {
        module: "crm",
        name: "CRM",
        version: "1.0.0",
        origin: { kind: "marketplace", name: "Équipe", pinned: false, edited: false },
        setup: { ready: true, left: 0, total: 0 },
        publications: [],
      } as unknown as ModuleOverview,
    ],
    updates: [{ module: "crm", available: "1.1.0", blocked: null, policy: "manual", rollback: "0.9.0" }] as never,
  });
  openModuleSettings("crm");
  renderSettings();
  expect(await screen.findByRole("button", { name: "Passer à la version 1.1.0" })).toBeInTheDocument();
  await user.click(await screen.findByRole("switch", { name: "Il se met à jour seul" }));
  const policy = (value: string) => ["updatePolicy.set", { scope: "module", id: "crm", policy: value }] as const;
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith(...policy("auto")));
  await user.click(screen.getByRole("button", { name: "Garder cette version" }));
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith(...policy("blocked")));

  expect(screen.getByText("Version 1.0.0 · Équipe")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Revenir à la version d’avant" }));
  await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Annuler" }));
  await user.click(screen.getByRole("button", { name: "Retirer" }));
  expect(await screen.findByRole("dialog", { name: /CRM/ })).toBeInTheDocument();
  const sent = vi.mocked(invoke).mock.calls.map(([command]) => command);
  expect(sent).not.toContain("marketplace.rollback");
  expect(sent).not.toContain("marketplace.uninstall");
});

it("un refus rend la version suivie d’avant, et le dit une seule fois", async () => {
  const user = userEvent.setup();
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "updatePolicy.set") throw new Error("Le dossier est en lecture seule.");
    return base(command, args as never);
  });
  const origin = { kind: "marketplace", name: "Équipe", pinned: false, edited: false };
  useModules.setState({
    overview: [
      { module: "crm", name: "CRM", version: "1.0.0", origin, setup: { ready: true, left: 0, total: 0 } } as never,
    ],
    updates: [{ module: "crm", available: null, policy: "manual", inheritedPolicy: "manual" }] as never,
  });
  openModuleSettings("crm");
  renderSettings();
  await user.click(await screen.findByRole("button", { name: "Garder cette version" }));
  const said = () => useNotifications.getState().items.map((item) => item.title);
  await waitFor(() => expect(said()).toEqual(["Politique de mise à jour inchangée"]));
  expect(screen.getByRole("button", { name: "Garder cette version" })).toBeInTheDocument();
});

it("ses comptes : celui à refaire le dit, et mène à sa ligne de Comptes", async () => {
  const user = userEvent.setup();
  useModules.setState({
    accounts: {
      clients: {
        clients: [
          {
            id: "forge",
            label: "Forge",
            status: "missingSecret",
            instances: [],
            usedBy: [{ module: "crm", moduleName: "CRM" }],
          },
          {
            id: "autre",
            label: "Autre",
            status: "ready",
            instances: [],
            usedBy: [{ module: "reunions", moduleName: "Réunions" }],
          },
        ],
        needs: [],
        redirectUri: null,
      },
      vault: [],
    } as never,
  });
  openModuleSettings("crm");
  renderSettings();
  expect(screen.queryByText("Autre")).toBeNull();
  await user.click(await screen.findByRole("button", { name: /Forge.*À refaire/ }));
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("comptes");
  expect(useModulesPage.getState().accounts).toBe("client:forge");
});

it("la page de création montre les fonctions, celles du skill qu’il n’a pas reçues, et les skills qu’il utilise", async () => {
  const base = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "functions.tests") return { functions: [] };
    return base?.(command, args as never);
  });
  useModules.setState({
    overview: [
      {
        module: "reunions",
        name: "Réunions",
        version: "1.0.0",
        origin: { kind: "local" },
        publications: [],
        skills: ["presentation-interne"],
        skill: {
          name: "bonjour",
          problems: [],
          described: true,
          functions: [
            { id: "saluer", file: "scripts/saluer.py", state: "exposed" },
            {
              id: "ts",
              state: "refused",
              reason: "Skill « bonjour », fonction « ts » : `runtime` bash, pwsh ou python attendu.",
            },
            { id: "compter", file: "scripts/compter.py", state: "exposed", inferred: true },
          ],
        },
      } as unknown as ModuleOverview,
    ],
  });
  const module = (useShell.getState().snapshot as Snapshot).modules[0];
  renderWithSocle(<ModulePage moduleId={module.id} />);

  // Fonctions : une ligne chacune, avec à quoi elle sert et son accès, en mots simples.
  const functions = await screen.findByRole("grid", { name: "Fonctions du module" });
  expect(within(functions).getByRole("row", { name: /resumer/ }).textContent).toMatch(
    /resumer.*Fonction resumer\..*Lecture/,
  );
  expect(within(functions).getByRole("row", { name: /saluer/ })).toBeInTheDocument();
  // Les fonctions du skill que le module n’a pas reçues, avec la raison.
  expect(screen.getByRole("heading", { name: "Fonctions du skill bonjour non reçues" })).toBeInTheDocument();
  expect(screen.getByText(/`runtime` bash, pwsh ou python attendu/)).toBeInTheDocument();
  expect(screen.queryByText("scripts/compter.py")).not.toBeInTheDocument();

  // Fonctionnalités : son skill et celui que suit l’agent de ses pages ; le donner à l’agent est un réglage d’Alfred.
  const features = screen.getByRole("grid", { name: "Fonctionnalités d’Alfred" });
  expect(within(features).getByRole("row", { name: /^Skills/ }).textContent).toMatch(/bonjour, presentation-interne/);
  expect(screen.queryByRole("switch", { name: "Donné à l’agent" })).not.toBeInTheDocument();
});

it("la page d’un module donne des dossiers à l’agent de ses pages : ajout par le sélecteur du système, retrait", async () => {
  const user = userEvent.setup();
  const granted: { id: string; path: string; label: string; grantedAt: string; grantedBy: string }[] = [];
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    const params = (args ?? {}) as Record<string, string>;
    if (command === "grants.list") return [];
    if (command === "folders.listAll") return granted.map((folder) => ({ ...folder, module: "reunions" }));
    if (command === "folders.grant") {
      const folder = { id: "rapports", path: params.path, label: "Rapports", grantedAt: "", grantedBy: "user" };
      granted.push(folder);
      return folder;
    }
    if (command === "folders.revoke") {
      granted.splice(0, granted.length);
      return null;
    }
    return base(command, args as never);
  });
  vi.mocked(pickFolder).mockResolvedValue("/Users/a/Rapports");
  openModuleSettings("reunions");
  renderSettings();
  await user.click(await screen.findByRole("button", { name: "Ajouter un dossier" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("folders.grant", { module: "reunions", path: "/Users/a/Rapports" });
  // L’événement du cœur fait relire la liste.
  const heard = vi.mocked(onNativeEvent).mock.calls.filter(([name]) => name === "folders:granted");
  for (const [, listener] of heard) act(() => listener(null));
  await user.click(await screen.findByRole("button", { name: /Retirer.*Rapports/ }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("folders.revoke", { module: "reunions", folder: "rapports" });
});

it("les programmes qu’il lance : état, version, commande d’installation à copier, programme à choisir", async () => {
  const user = userEvent.setup();
  let chosen: string | null = null;
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    const params = (args ?? {}) as Record<string, string | null>;
    if (command === "cli.list")
      return [
        {
          name: "gws",
          command: "gws",
          path: chosen,
          chosen: chosen !== null,
          version: chosen ? "0.4.2" : null,
          expected: ">=0.4",
          state: chosen ? "ok" : "missing",
          install: "brew install gws",
          allow: ["gmail"],
          fromSkill: true,
        },
        {
          name: "gh",
          command: "gh",
          path: "/opt/homebrew/bin/gh",
          chosen: false,
          version: "2.1.0",
          expected: ">=2.5",
          state: "outdated",
          install: null,
          allow: [],
          fromSkill: false,
        },
      ];
    if (command === "cli.choose") {
      chosen = params.path ?? null;
      return null;
    }
    return base(command, args as never);
  });
  vi.mocked(pickFile).mockResolvedValue("/Users/a/bin/gws");
  openModuleSettings("reunions");
  renderSettings();
  const list = () => screen.getByRole("list", { name: "Les programmes qu’il lance" });
  await waitFor(() => expect(screen.getByText("Introuvable")).toBeInTheDocument());
  // Les autres parties sont lues : plus rien ne s’ajoute à la page.
  await waitFor(() => expect(screen.getByRole("heading", { name: "L’IA qu’il utilise" })).toBeInTheDocument());
  expect(within(list()).getByText("Version 2.1.0, il faut la >=2.5")).toBeInTheDocument();
  // La commande d’installation se copie ; Alfred ne la lance pas.
  await user.click(within(list()).getByRole("button", { name: /brew install gws/ }));
  expect(await navigator.clipboard.readText()).toBe("brew install gws");
  await user.click(within(list()).getByRole("button", { name: "Choisir le programme, gws" }));
  await waitFor(() =>
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.choose", {
      module: "reunions",
      name: "gws",
      path: "/Users/a/bin/gws",
    }),
  );
  expect(await within(list()).findByText("0.4.2")).toBeInTheDocument();
  await user.click(within(list()).getByRole("button", { name: /Reprendre celui/ }));
  await waitFor(() =>
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.choose", { module: "reunions", name: "gws", path: null }),
  );
});

it("Découvrir : l’ancien lien des marketplaces y mène, et « Ajouter une source » ouvre sa fenêtre", async () => {
  const user = userEvent.setup();
  useModules.setState({ marketplaces: [], catalog: [] });
  openSettings("plugins:catalog");
  renderSettings();
  expect(await screen.findByRole("tab", { name: "Découvrir" })).toHaveAttribute("aria-selected", "true");
  await user.click((await screen.findAllByRole("button", { name: "Ajouter une source" }))[0] as HTMLElement);
  expect(await screen.findByRole("dialog", { name: "Ajouter un marketplace" })).toBeInTheDocument();
  expect(useModulesPage.getState().tab).toBe("catalog");
});

it("profil utilisateur : les skills, à activer ou couper, sont dans les Réglages", async () => {
  useShell.setState({ profile: "user", activeTab: { [SETTINGS_SECTION]: "skills" } });
  renderSettings();
  expect(await screen.findByRole("tab", { name: "Dans cet espace" })).toHaveAttribute("aria-selected", "true");
  await waitFor(() => expect(useModulesPage.getState().tab).toBe("skills"));
});

it("profil utilisateur : un module s’ouvre sur sa page des Réglages, jamais sur Plugins", () => {
  useShell.setState({ profile: "user", view: { kind: "agent" } });
  openModules({ module: "crm" });
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:crm");
});

it("l’autorisation de l’agent du module : imposée plus large, elle attend l’accord, puis se montre grisée", async () => {
  const user = userEvent.setup();
  useModuleModels.setState({ values: {}, autonomies: {}, errors: {} });
  useModuleAgentConsents.setState({ consented: {} });
  useAgents.setState({ defaults: { provider: "claude", autonomy: "strict", models: {} } });
  const snapshot = useShell.getState().snapshot as Snapshot;
  useShell.setState({
    snapshot: {
      ...snapshot,
      modules: snapshot.modules.map((module) =>
        module.id === "reunions" ? { ...module, agent: { autonomy: "ask" as const } } : module,
      ),
    },
  });
  let consented: string | null = null;
  const base = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "moduleAgent.status") return { consented };
    if (command === "moduleAgent.consent") {
      consented = "ask";
      return { consented };
    }
    return base?.(command, args as never);
  });
  openModuleSettings("reunions");
  renderSettings();
  // Sans accord, le choix de l’utilisateur reste ; le module dit ce qu’il demande.
  expect(await screen.findByText(/Réunions demande : /)).toBeInTheDocument();
  expect(screen.queryByText("Choisi par Réunions")).toBeNull();
  await user.click(screen.getByRole("button", { name: "Accepter" }));
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith("moduleAgent.consent", { module: "reunions" }));
  // Accepté : l’autorisation imposée s’applique, verrouillée, et l’accord se retire.
  expect(await screen.findByRole("button", { name: /Choisi par Réunions/ })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Accepter" })).toBeNull();
});

it("la page de création impose l’agent du module : l’autorisation part dans module.json", async () => {
  const user = userEvent.setup();
  const base = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "moduleAgent.set") return { consented: (args as { agent: { autonomy?: string } }).agent.autonomy };
    if (command === "functions.tests") return { functions: [] };
    return base?.(command, args as never);
  });
  const module = (useShell.getState().snapshot as Snapshot).modules[0] as ModuleSummary;
  renderWithSocle(<ModulePage moduleId={module.id} />);
  // L’agent du module se règle depuis sa ligne des Fonctionnalités : ses menus, en champs.
  await user.click(await screen.findByRole("button", { name: "Régler : Agent du module" }));
  await user.click(await screen.findByRole("button", { name: /Autorisations/ }));
  await user.click(await screen.findByRole("option", { name: "Toujours demander" }));
  await waitFor(() =>
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("moduleAgent.set", {
      module: module.id,
      agent: { autonomy: "strict" },
    }),
  );
});

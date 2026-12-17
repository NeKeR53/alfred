import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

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
import { SettingsModal } from "../../../shell/SettingsModal";
import { useShell } from "../../../shell/store";
import { useModuleAgentConsents } from "../../agent/moduleAgent";
import { useModuleModels } from "../../agent/moduleModel";
import { useAgents } from "../../agent/store";
import { openModuleSettings } from "../../settings/open";
import { settingsTabs } from "../../settings/tabs";
import type { AiSetupStep } from "../../setup/api";
import { useOnboarding } from "../../setup/Onboarding";
import { type Skill, useSkills } from "../../skills/store";
import { pressRowAction } from "../../space/sections.test-helper";
import { renderWithSocle } from "../settingsHarness";
import { type ModuleOverview, useModules } from "../store";
import ModuleDetail from "./ModuleDetail";
import { openModules, useModulesPage } from "./open";

/**
 * Les réglages d’un module vivent dans Réglages, groupe « Modules », une page par module : son modèle d’IA, les
 * modèles de ses fonctionnalités, son contenu (fonctions avec leur provenance), puis son skill et sa mise en route.
 */
const tabs = settingsTabs.map((tab) => ({ ...tab, useSections: undefined, render: () => <p>Rubrique {tab.label}</p> }));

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

beforeEach(() => {
  useShell.setState({ view: { kind: "agent" }, activeTab: {} });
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

it("chaque module a son entrée dans le groupe « Modules » des Réglages, par ordre alphabétique", () => {
  renderSettings();
  const nav = screen.getByRole("navigation", { name: "Rubriques des réglages" });
  // « Modules » deux fois : la rubrique d’Extensions (installés et proposés), puis le titre du groupe des modules.
  expect(within(nav).getAllByText("Modules")).toHaveLength(2);
  const crm = within(nav).getByText("CRM");
  const reunions = within(nav).getByText("Réunions");
  expect(crm.compareDocumentPosition(reunions) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

/** L’action d’une section : directe, ou dans son menu « … » quand la place manque. */
async function pressSectionAction(user: ReturnType<typeof userEvent.setup>, scope: HTMLElement, name: string) {
  const direct = within(scope).queryByRole("button", { name });
  if (direct) return user.click(direct);
  await user.click(within(scope).getAllByRole("button", { name: "Plus d'actions" })[0]);
  await user.click(await screen.findByRole("menuitem", { name }));
}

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

it("la page d’un module ne montre que l’usage : mise en route, modèle d’IA, fonctionnalités, dossiers", async () => {
  const user = userEvent.setup();
  mockSetup(true);
  openModuleSettings("reunions");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:reunions");
  renderSettings();
  const nav = screen.getByRole("navigation", { name: "Rubriques des réglages" });
  expect(within(nav).getByText("Réunions").closest("[aria-current]")).toHaveAttribute("aria-current", "page");

  // Le modèle de l’assistant, puis les modèles des fonctionnalités, sans le nom du module devant.
  expect(await screen.findByText("Données secrètes")).toBeInTheDocument();
  expect(await screen.findByText("Fonctionnalités d’IA")).toBeInTheDocument();
  expect(await screen.findByText("Transcription des réunions")).toBeInTheDocument();
  expect(screen.queryByText(/Réunions · Transcription/)).not.toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Dossiers" })).toBeInTheDocument();
  // Plus de descriptions qui répètent les libellés.
  expect(screen.queryByText(/Reprendre les étapes/)).not.toBeInTheDocument();
  expect(screen.queryByText(/lit et écrit dans ces dossiers/)).not.toBeInTheDocument();

  // Rien de ce qui sert à fabriquer le module : ni fonctions, ni skill, ni pages.
  expect(screen.queryByText("Skill bonjour")).not.toBeInTheDocument();
  expect(screen.queryByText("resumer")).not.toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "Pages" })).not.toBeInTheDocument();

  // La mise en route : un seul bouton, en tête de page, nommé d’après ce qui reste à faire ; il ouvre cette étape.
  expect(screen.queryByText("Mise en route")).not.toBeInTheDocument();
  // La mise en route vient avant le modèle d’IA ; son action est directe, ou dans le menu « … » de sa section.
  const secret = screen.getByText("Données secrètes");
  const direct = screen.queryByRole("button", { name: "Configurer Clever Cloud" });
  const trigger = direct ?? screen.getAllByRole("button", { name: "Plus d'actions" })[0];
  expect(trigger.compareDocumentPosition(secret) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  if (direct) await user.click(direct);
  else {
    await user.click(trigger);
    await user.click(await screen.findByRole("menuitem", { name: "Configurer Clever Cloud" }));
  }
  expect(useOnboarding.getState()).toMatchObject({ module: "reunions", start: "resume", step: "reunions/cloud" });
});

it("tout est prêt : « Reconfigurer » reprend le parcours du début", async () => {
  const user = userEvent.setup();
  mockSetup(false);
  openModuleSettings("reunions");
  renderSettings();
  expect(await screen.findByText("Données secrètes")).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByText(/Configurer/)).not.toBeInTheDocument());
  await pressSectionAction(user, document.body, "Reconfigurer");
  expect(useOnboarding.getState()).toMatchObject({ module: "reunions", start: "intro" });
});

it("un module sans fonctionnalité d’IA n’en montre pas la section", async () => {
  openModuleSettings("crm");
  renderSettings();
  expect(await screen.findByText("Données secrètes")).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByText("Fonctionnalités d’IA")).not.toBeInTheDocument());
});

it("la vue Création montre les fonctions, toutes celles du skill, et le skill qui se donne à l’agent", async () => {
  const user = userEvent.setup();
  const calls: unknown[] = [];
  const base = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "skills.setActive") {
      calls.push(args);
      return null;
    }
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
  useSkills.setState({
    list: { space: [{ name: "bonjour", active: false, deliveredBy: "reunions" } as Skill], local: [] },
  });
  const module = (useShell.getState().snapshot as Snapshot).modules[0];
  const { container } = renderWithSocle(<ModuleDetail moduleId={module.id} />);
  const dialog = container;

  // Fonctions : chacune sur une ligne, avec sa provenance ; aucune page ne s’en sert, c’est dit sans bruit.
  expect((await within(dialog).findAllByText(/Skill bonjour/)).length).toBeGreaterThan(0);
  // (La rubrique Pages, vide, dit aussi « Aucune page. » : seules les lignes des fonctions comptent.)
  expect(within(dialog).getAllByText(/· Aucune page ·/).length).toBe(2);
  // Les fonctions du skill que le module n’a pas reçues, avec la raison.
  expect(within(dialog).getByRole("heading", { name: "Pas reçues du skill bonjour" })).toBeInTheDocument();
  expect(within(dialog).getByText("Refusée")).toBeInTheDocument();
  expect(within(dialog).getByText(/`runtime` bash, pwsh ou python attendu/)).toBeInTheDocument();
  // Un script que rien ne décrit est une fonction du module, pas un reste : ni « Non décrite », ni alfred.skill.json.
  expect(within(dialog).queryByText(/alfred\.skill\.json/)).not.toBeInTheDocument();
  expect(within(dialog).queryByText("scripts/compter.py")).not.toBeInTheDocument();

  // Skills : celui du module, puis un interrupteur pour le donner à l’agent, puis les autres skills de ses pages.
  // Pas d’étiquette « Donné / Pas donné à l’agent » : l’état se lit sur l’interrupteur.
  const give = await within(dialog).findByRole("switch", { name: "Donné à l’agent" });
  expect(give).not.toBeChecked();
  expect(within(dialog).queryByText("Pas donné à l’agent")).not.toBeInTheDocument();
  expect(within(dialog).getByText("Skill presentation-interne")).toBeInTheDocument();
  await user.click(give);
  expect(calls).toEqual([{ name: "bonjour", active: true }]);
  await waitFor(() => expect(within(dialog).getByRole("switch", { name: "Donné à l’agent" })).toBeChecked());
});

it("la page d’un module donne des dossiers à l’agent de ses pages : ajout par le sélecteur du système, retrait", async () => {
  const user = userEvent.setup();
  const granted: { id: string; path: string; label: string; grantedAt: string; grantedBy: string }[] = [];
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    const params = (args ?? {}) as Record<string, string>;
    if (command === "folders.list") return [...granted];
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
  expect(await screen.findByRole("heading", { name: "Dossiers" })).toBeInTheDocument();
  // Liste vide : un seul mot, sans description ; le bouton d’ajout est l’action de la section, à côté du titre.
  expect(await screen.findByText("Aucun dossier.")).toBeInTheDocument();
  const section = screen.getByRole("heading", { name: "Dossiers" }).closest("section") as HTMLElement;
  await pressSectionAction(user, section, "Ajouter un dossier");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("folders.grant", { module: "reunions", path: "/Users/a/Rapports" });
  expect(await screen.findByText("/Users/a/Rapports")).toBeInTheDocument();
  await pressRowAction(user, "Rapports", "Retirer");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("folders.revoke", { module: "reunions", folder: "rapports" });
});

it("outils en ligne de commande du module : état, version, commande d’installation à copier, programme à choisir", async () => {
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
  const heading = await screen.findByRole("heading", { name: "Outils en ligne de commande" });
  const section = heading.closest("section") as HTMLElement;
  expect(
    await within(section).findByText("Introuvable. Installation : brew install gws · Déclaré par le skill"),
  ).toBeInTheDocument();
  expect(within(section).getByText("Trop ancien : 2.1.0, attendu >=2.5 · /opt/homebrew/bin/gh")).toBeInTheDocument();
  // La commande d’installation se copie ; Alfred ne la lance pas.
  await pressRowAction(user, "gws", "Copier la commande d’installation");
  expect(await navigator.clipboard.readText()).toBe("brew install gws");
  await pressRowAction(user, "gws", "Choisir le programme");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.choose", {
    module: "reunions",
    name: "gws",
    path: "/Users/a/bin/gws",
  });
  expect(await within(section).findByText("0.4.2 · /Users/a/bin/gws · Déclaré par le skill")).toBeInTheDocument();
  // Sans pastille : l’état est dans le texte, l’attente de version seulement si elle n’est pas satisfaite.
  expect(within(section).queryByText(/attendu >=0.4/)).not.toBeInTheDocument();
  await pressRowAction(user, "gws", "Revenir au programme trouvé");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.choose", { module: "reunions", name: "gws", path: null });
});

it("un module sans outil en ligne de commande n’en montre pas la section", async () => {
  openModuleSettings("reunions");
  renderSettings();
  expect(await screen.findByRole("heading", { name: "Dossiers" })).toBeInTheDocument();
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.list", { module: "reunions" }));
  expect(screen.queryByRole("heading", { name: "Outils en ligne de commande" })).not.toBeInTheDocument();
});

const plugin = (module: string, name: string) =>
  ({
    module,
    name,
    version: "1.0.0",
    description: "",
    readOnly: false,
    hidden: false,
    origin: { kind: "local" },
    setup: { ready: true, left: 0, total: 0 },
    update: null,
    publications: [],
    share: null,
    status: { label: "Actif", tone: "success" },
  }) as unknown as ModuleOverview;

it("Réglages : Modules, Marketplaces, Skills, Comptes et clés dans le groupe Extensions ; le groupe Modules ne tient que les modules", async () => {
  useShell.setState({ activeTab: { [SETTINGS_SECTION]: "plugins:catalog" } });
  renderSettings();
  const nav = screen.getByRole("navigation", { name: "Rubriques des réglages" });
  const labels = [...nav.querySelectorAll<HTMLElement>("button[data-category]")].map((item) => item.textContent);
  expect(labels.slice(labels.indexOf("Marketplaces") - 1)).toEqual([
    "Modules",
    "Marketplaces",
    "Skills",
    "Comptes et clés",
    "CRM",
    "Réunions",
  ]);
  const titles = within(nav)
    .getAllByText(/^(Extensions|Modules)$/)
    .filter((title) => !title.closest("button"))
    .map((title) => title.textContent);
  expect(titles).toEqual(["Extensions", "Modules"]);
  for (const label of ["Modules installés", "Mes modules"])
    expect(within(nav).queryByRole("button", { name: label })).not.toBeInTheDocument();
  // Les marketplaces de modules et de skills, sur toute la rubrique.
  expect(await screen.findByRole("region", { name: "Marketplaces" })).toBeInTheDocument();
  expect(useModulesPage.getState().tab).toBe("catalog");
});

it("Réglages, Marketplaces : « Ajouter un marketplace de modules » ouvre sa fenêtre, panneau de droite fermé", async () => {
  const user = userEvent.setup();
  useShell.setState({ activeTab: { [SETTINGS_SECTION]: "plugins:catalog" } });
  useModules.setState({ marketplaces: [], catalog: [] });
  useModulesPage.setState({ catalog: null });
  renderSettings();
  const list = await screen.findByRole("region", { name: "Marketplaces" });
  await user.click(within(list).getByRole("button", { name: /Ajouter un marketplace de modules/ }));
  expect(await screen.findByRole("dialog", { name: "Ajouter un marketplace" })).toBeInTheDocument();
});

it("profil utilisateur : les skills, à activer ou couper, sont dans les Réglages", async () => {
  useShell.setState({ profile: "user", activeTab: { [SETTINGS_SECTION]: "plugins:skills" } });
  renderSettings();
  expect(await screen.findByRole("region", { name: "Skills" })).toBeInTheDocument();
  expect(useModulesPage.getState().tab).toBe("skills");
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
  expect(await screen.findByText("Plus de liberté demandée")).toBeInTheDocument();
  expect(screen.getByText(/Le module demande « Demander hors de ses dossiers »/)).toBeInTheDocument();
  await pressRowAction(user, "Plus de liberté demandée", "Accepter");
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith("moduleAgent.consent", { module: "reunions" }));
  // Accepté : l’autorisation imposée s’applique, grisée, et l’accord se retire.
  expect(await screen.findByText("Imposé par le module")).toBeInTheDocument();
  expect(screen.getByText(/Vous avez accepté « Demander hors de ses dossiers »/)).toBeInTheDocument();
});

it("le panneau du module impose l’agent du module : l’autorisation part dans module.json", async () => {
  const user = userEvent.setup();
  const base = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "moduleAgent.set") return { consented: (args as { agent: { autonomy?: string } }).agent.autonomy };
    if (command === "functions.tests") return { functions: [] };
    return base?.(command, args as never);
  });
  const module = (useShell.getState().snapshot as Snapshot).modules[0] as ModuleSummary;
  renderWithSocle(<ModuleDetail moduleId={module.id} />);
  // La rubrique Agent est repliée à l’ouverture.
  await user.click(await screen.findByRole("button", { name: /^Agent/ }));
  await user.click(await screen.findByRole("button", { name: "Autorisations" }));
  await user.click(await screen.findByRole("menuitemradio", { name: "Toujours demander" }));
  await waitFor(() =>
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("moduleAgent.set", {
      module: module.id,
      agent: { autonomy: "strict" },
    }),
  );
});

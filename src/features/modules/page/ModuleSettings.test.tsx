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

import { invoke, onNativeEvent, pickFolder } from "../../../lib/native";
import type { ModuleSummary, ResolvedFunction, Snapshot } from "../../../lib/types";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { SettingsModal } from "../../../shell/SettingsModal";
import { useShell } from "../../../shell/store";
import { openModuleSettings } from "../../settings/open";
import { settingsTabs } from "../../settings/tabs";
import type { AiSetupStep } from "../../setup/api";
import { type Skill, useSkills } from "../../skills/store";
import { pressRowAction } from "../../space/sections.test-helper";
import { renderWithSocle } from "../settingsHarness";
import { type ModuleOverview, useModules } from "../store";
import { useModulesPage } from "./open";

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
  expect(within(nav).getByText("Modules")).toBeInTheDocument();
  const crm = within(nav).getByText("CRM");
  const reunions = within(nav).getByText("Réunions");
  expect(crm.compareDocumentPosition(reunions) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

it("la page d’un module réunit son modèle d’IA, ses fonctionnalités d’IA, ses fonctions avec leur provenance et sa mise en route", async () => {
  const user = userEvent.setup();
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

  // Chaque fonction dit d’où elle vient : le module, ou son skill.
  expect(screen.getByText("Skill bonjour")).toBeInTheDocument();
  expect(screen.getAllByText("Module").length).toBeGreaterThan(0);

  // Mise en route et fiche dans Plugins, depuis la même page.
  expect(screen.getByText("Skill et mise en route")).toBeInTheDocument();
  await pressRowAction(user, "Fiche dans Plugins", "Ouvrir la fiche");
  // Sans quitter les Réglages : la rubrique Modules installés, sur la fiche du module.
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("plugins:installed");
  expect(useModulesPage.getState().installed).toBe("reunions");
});

it("un module sans fonctionnalité d’IA n’en montre pas la section", async () => {
  openModuleSettings("crm");
  renderSettings();
  expect(await screen.findByText("Données secrètes")).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByText("Fonctionnalités d’IA")).not.toBeInTheDocument());
});

it("le skill livré par le module se donne à l’agent ou se retire, depuis la page du module", async () => {
  const user = userEvent.setup();
  const calls: unknown[] = [];
  const base = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "skills.setActive") {
      calls.push(args);
      return null;
    }
    return base?.(command, args as never);
  });
  useModules.setState({
    overview: [{ module: "reunions", skill: { name: "bonjour", problems: [] } } as unknown as ModuleOverview],
  });
  useSkills.setState({
    list: { space: [{ name: "bonjour", active: false, deliveredBy: "reunions" } as Skill], local: [] },
  });
  openModuleSettings("reunions");
  renderSettings();
  expect(await screen.findByText("Pas donné à l’agent")).toBeInTheDocument();
  await pressRowAction(user, "Skill bonjour", "Donner à l’agent");
  expect(calls).toEqual([{ name: "bonjour", active: true }]);
  expect(await screen.findByText("Donné à l’agent")).toBeInTheDocument();
  await pressRowAction(user, "Skill bonjour", "Retirer à l’agent");
  expect(calls).toEqual([
    { name: "bonjour", active: true },
    { name: "bonjour", active: false },
  ]);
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
  expect(await screen.findByText("Dossiers de l’ordinateur")).toBeInTheDocument();
  expect(await screen.findByText(/Aucun dossier/)).toBeInTheDocument();
  // L’action de la section : directe, ou dans son menu « … » quand la place manque.
  const section = screen.getByRole("heading", { name: "Dossiers de l’ordinateur" }).closest("section") as HTMLElement;
  const direct = within(section).queryByRole("button", { name: "Ajouter un dossier" });
  if (direct) await user.click(direct);
  else {
    await user.click(within(section).getAllByRole("button", { name: "Plus d'actions" })[0]);
    await user.click(await screen.findByRole("menuitem", { name: "Ajouter un dossier" }));
  }
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("folders.grant", { module: "reunions", path: "/Users/a/Rapports" });
  expect(await screen.findByText("/Users/a/Rapports")).toBeInTheDocument();
  await pressRowAction(user, "Rapports", "Retirer");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("folders.revoke", { module: "reunions", folder: "rapports" });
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

it("les listes de Plugins sont dans les Réglages : une rubrique pleine par liste, avec sa fiche", async () => {
  const user = userEvent.setup();
  useModules.setState({
    overview: [plugin("reunions", "Réunions"), plugin("crm", "CRM")],
  });
  useShell.setState({ activeTab: { [SETTINGS_SECTION]: "plugins:installed" } });
  renderSettings();
  const nav = screen.getByRole("navigation", { name: "Rubriques des réglages" });
  expect(within(nav).getByText("Plugins")).toBeInTheDocument();
  for (const label of ["Modules installés", "Skills", "Comptes et clés", "Marketplaces"])
    expect(within(nav).getByRole("button", { name: label })).toBeInTheDocument();
  // La liste de la page Plugins, sur toute la rubrique ; l’onglet suit la rubrique.
  const region = await screen.findByRole("region", { name: "Modules installés" });
  await user.click(await within(region).findByText("CRM"));
  expect(useModulesPage.getState().tab).toBe("installed");
  // Un clic ouvre la fiche du module, dans la zone de droite de la rubrique.
  await waitFor(() => expect(useModulesPage.getState().installed).toBe("crm"));
  expect(await screen.findByRole("region", { name: "Panneau de droite" })).toBeInTheDocument();
  await user.click(within(nav).getByRole("button", { name: "Comptes et clés" }));
  await waitFor(() => expect(useModulesPage.getState().tab).toBe("accounts"));
});

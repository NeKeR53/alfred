import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke, onNativeEvent } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useShell } from "../../shell/store";
import { useHarnesses } from "../agent/harness/installed";
import type { ProbeResult } from "../agent/harness/native";
import type { ClientItem } from "../clients/api";
import { type ModuleOverview, useModules } from "../modules/store";
import { useOnboarding } from "../setup/Onboarding";
import { pressRowAction, renderSections } from "../space/sections.test-helper";
import { stepStates, useStartRubric } from "./StartRubric";
import { useStartProgress } from "./startProgress";

/** « Premiers pas », en tête des Réglages : les étapes calculées, leur progression, puis ce qui attend un geste. */
function overview(module: string, name: string, extra: Partial<ModuleOverview> = {}): ModuleOverview {
  return {
    module,
    name,
    version: "1.0.0",
    description: "",
    readOnly: false,
    hidden: false,
    origin: { kind: "marketplace", name: "Équipe", pinned: false, edited: false },
    setup: { ready: true, left: 0, total: 2 },
    update: null,
    publications: [],
    share: null,
    status: { label: "Prêt", tone: "success" },
    ...extra,
  };
}

const update = {
  blocked: null,
  pinned: false,
  sourceMissing: false,
  withdrawn: false,
  locallyModified: false,
  edited: false,
};

const ready = (installed: boolean) => ({ status: "ready" as const, value: { installed } as unknown as ProbeResult });
const client = (id: string, status: ClientItem["status"]) => ({ id, status }) as unknown as ClientItem;
const accounts = (list: ClientItem[]) => ({
  clients: { clients: list, needs: [], redirectUri: null },
  vault: [],
});

let snapshotPath: string;
let providers: unknown;
let backupSettings: unknown;

/** Un espace neuf à chaque test : les dernières valeurs connues ne passent pas d’un test à l’autre. */
function openSpace(modules: number) {
  snapshotPath = `/espaces/${Math.random()}`;
  useShell.setState({
    view: { kind: "agent" },
    snapshot: {
      path: snapshotPath,
      name: "Atelier",
      modules: Array.from({ length: modules }, (_, index) => ({ id: `m${index}`, name: `M${index}` })),
      sections: [],
    } as unknown as Snapshot,
  });
}

/** La ligne d’une étape, et son état (`data-step`). */
const stepOf = (label: string) => screen.getByText(label).closest("[data-step]")?.getAttribute("data-step");

beforeEach(() => {
  providers = { providers: [], service: null, default: { mode: "auto", effective: "local", host: null } };
  backupSettings = { keep: 14 };
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ai.providers") return providers;
    if (command === "backups.settings") return backupSettings;
    throw new Error("absent du test");
  });
  useModules.setState({ overview: [], accounts: accounts([]), failures: {} });
  useHarnesses.setState({ probes: { claude: ready(false), codex: ready(false), opencode: ready(false) } });
  useOnboarding.setState({ module: null });
  localStorage.removeItem("alfred.premiers-pas");
  useStartProgress.setState({ progress: undefined, finished: false });
  openSpace(0);
});

it("la première étape non faite est celle du moment ; les suivantes restent à faire", () => {
  expect(stepStates([{ done: true }, { done: false }, { done: true }, { done: false }])).toEqual([
    "done",
    "current",
    "done",
    "todo",
  ]);
});

it("calcule chaque étape depuis l’état d’Alfred, et sa progression", async () => {
  renderSections(useStartRubric, "Premiers pas");
  // Les lectures répondent : l’IA et les sauvegardes ont leur étape.
  await screen.findByText("Mettre vos sauvegardes à l’abri");
  expect(stepOf("Choisir votre espace de travail")).toBe("done");
  expect(stepOf("Brancher un agent")).toBe("current");
  // L’étape du moment dit quoi faire et a son bouton principal.
  expect(screen.getByText(/Installez Claude Code, Codex ou OpenCode/)).toBeInTheDocument();
  expect(stepOf("Choisir où tourne l’IA")).toBe("todo");
  expect(stepOf("Installer un premier module")).toBe("todo");
  expect(stepOf("Mettre vos sauvegardes à l’abri")).toBe("todo");
  // Aucun compte demandé par un module : l’étape n’a pas de sens, elle n’apparaît pas.
  expect(screen.queryByText("Tester vos comptes")).not.toBeInTheDocument();
  // Le menu des Réglages montre l’avancée, sans rien relire : la rubrique l’a gardée.
  await waitFor(() =>
    expect(useStartProgress.getState()).toEqual({
      progress: { space: snapshotPath, done: 1, total: 5 },
      finished: false,
    }),
  );
});

it("tout fait : agent installé, IA choisie, modules, comptes prêts, copie dans un autre dossier", async () => {
  openSpace(2);
  providers = { providers: [], service: null, default: { mode: "local", effective: "local", host: null } };
  backupSettings = { keep: 14, copyDir: "/Volumes/Disque/Alfred" };
  useHarnesses.setState({ probes: { claude: ready(true), codex: ready(false), opencode: ready(true) } });
  useModules.setState({ accounts: accounts([client("jira", "ready"), client("gitlab", "ready")]) });
  renderSections(useStartRubric, "Premiers pas");
  await waitFor(() => expect(stepOf("Mettre vos sauvegardes à l’abri")).toBe("done"));
  await waitFor(() => expect(stepOf("Choisir où tourne l’IA")).toBe("done"));
  for (const label of [
    "Choisir votre espace de travail",
    "Brancher un agent",
    "Choisir où tourne l’IA",
    "Installer un premier module",
    "Tester vos comptes",
    "Mettre vos sauvegardes à l’abri",
  ])
    expect(stepOf(label)).toBe("done");
  await waitFor(() =>
    expect(useStartProgress.getState()).toEqual({
      progress: { space: snapshotPath, done: 6, total: 6 },
      finished: true,
    }),
  );
});

it("compte les comptes pas encore prêts", async () => {
  useModules.setState({ accounts: accounts([client("jira", "ready"), client("gitlab", "toValidate")]) });
  renderSections(useStartRubric, "Premiers pas");
  expect(await screen.findByText(/1 compte n’est pas encore prêt/)).toBeInTheDocument();
  expect(stepOf("Tester vos comptes")).not.toBe("done");
});

it("un service qui ne répond jamais : l’écran s’affiche, l’étape attend sans être supposée", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  useHarnesses.setState({ probes: {} });
  localStorage.removeItem("alfred.agents.installed");
  renderSections(useStartRubric, "Premiers pas");
  expect(stepOf("Choisir votre espace de travail")).toBe("done");
  // Agents jamais vérifiés, modèles et sauvegardes sans réponse : ces étapes n’apparaissent pas.
  expect(screen.queryByText("Brancher un agent")).not.toBeInTheDocument();
  expect(screen.queryByText("Choisir où tourne l’IA")).not.toBeInTheDocument();
  expect(screen.queryByText("Mettre vos sauvegardes à l’abri")).not.toBeInTheDocument();
  // La progression attend les réponses : « 1 étape sur 1 faite » se lirait comme fini.
  expect(useStartProgress.getState().progress).toBeUndefined();
  expect(screen.queryByText("Ce qui attend un geste")).not.toBeInTheDocument();
});

it("une lecture en échec reste à faire et le dit", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ai.providers") throw new Error("Cœur injoignable");
    if (command === "backups.settings") return backupSettings;
    throw new Error("absent du test");
  });
  renderSections(useStartRubric, "Premiers pas");
  expect(await screen.findByText("Cet état n’a pas pu être lu : Cœur injoignable")).toBeInTheDocument();
  expect(stepOf("Choisir où tourne l’IA")).not.toBe("done");
});

it("une étape mène à sa rubrique", async () => {
  const user = userEvent.setup();
  renderSections(useStartRubric, "Premiers pas");
  await user.click(screen.getByRole("button", { name: "Voir l’agent" }));
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modeles");
});

it("« Ce qui attend un geste » : modules à terminer, mises à jour et partages en échec, avec leur bouton", async () => {
  const user = userEvent.setup();
  useModules.setState({
    overview: [
      overview("jira", "Jira", { setup: { ready: false, left: 1, total: 3 } }),
      overview("gitlab", "GitLab", { update: { ...update, available: "2.4.0" } }),
      overview("crm", "CRM", { update: { ...update, available: "3.0.0", pinned: true } }),
      overview("cache", "Cache", { hidden: true, setup: { ready: false, left: 2, total: 2 } }),
      overview("notes", "Notes", {
        share: { linked: true, url: null, lastSync: null, lastError: "Dépôt injoignable", problems: [] },
      }),
    ],
  });
  renderSections(useStartRubric, "Premiers pas");
  expect(screen.getByText("Terminer Jira")).toBeInTheDocument();
  expect(screen.getByText("1 étape sur 3 à faire.")).toBeInTheDocument();
  expect(screen.getByText("Mettre à jour GitLab")).toBeInTheDocument();
  expect(screen.getByText("Partage de Notes en échec")).toBeInTheDocument();
  // Un module figé ne propose pas sa mise à jour ; un module masqué n’attend rien.
  expect(screen.queryByText("Mettre à jour CRM")).not.toBeInTheDocument();
  expect(screen.queryByText("Terminer Cache")).not.toBeInTheDocument();

  await pressRowAction(user, "Terminer Jira", "Reprendre");
  expect(useOnboarding.getState()).toMatchObject({ module: "jira", start: "resume" });
  // Un module installé s’ouvre sur sa page des Réglages, où sa version attend.
  await pressRowAction(user, "Mettre à jour GitLab", "Voir");
  await waitFor(() => expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:gitlab"));
});

it("rien n’attend : pas de section vide", () => {
  useModules.setState({ overview: [overview("jira", "Jira")] });
  renderSections(useStartRubric, "Premiers pas");
  expect(screen.queryByText("Ce qui attend un geste")).not.toBeInTheDocument();
});

it("une lecture des modules en échec se dit, elle ne passe pas pour « rien n’attend »", async () => {
  useModules.setState({ overview: undefined, failures: { overview: "Espace illisible" } });
  renderSections(useStartRubric, "Premiers pas");
  expect(await screen.findByText(/Les modules n’ont pas pu être lus : Espace illisible/)).toBeInTheDocument();
});

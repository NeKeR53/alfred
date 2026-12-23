import { screen, waitFor, within } from "@testing-library/react";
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
import { type CatalogEntry, useModules } from "../modules/store";
import { useInstall } from "../setup/install";
import { renderSections } from "../space/sections.test-helper";
import { useStartRubric } from "./StartRubric";
import { useStartProgress } from "./startProgress";

/** « Premiers pas » : une question à la fois, qui se règle sur place. */
const ready = (installed: boolean) => ({ status: "ready" as const, value: { installed } as unknown as ProbeResult });
const entry = (id: string, name: string) =>
  ({
    key: `equipe/${id}`,
    marketplace: { id: "equipe", name: "Équipe" },
    module: { id, name, version: "1.0.0", description: "", installed: null, requires: [], errors: [] },
  }) as unknown as CatalogEntry;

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

const question = (name: string) => screen.findByRole("heading", { name });
/** Les étapes déjà faites, dites par la liste. */
const doneSteps = () =>
  within(screen.getByRole("list", { name: "Premiers pas" }))
    .getAllByRole("listitem")
    .filter((item) => /fait/.test(item.textContent ?? ""))
    .map((item) => item.textContent?.replace(/\s*\(fait\)/, ""));

beforeEach(() => {
  providers = { providers: [], service: null, default: { mode: "local", effective: "local", host: null } };
  backupSettings = { keep: 14 };
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ai.providers") return providers;
    if (command === "backups.settings") return backupSettings;
    throw new Error("absent du test");
  });
  useModules.setState({ overview: [], catalog: [], marketplaces: [], failures: {} });
  useHarnesses.setState({ probes: { claude: ready(false), codex: ready(false), opencode: ready(false) } });
  localStorage.removeItem("alfred.premiers-pas");
  useStartProgress.setState({ progress: undefined, finished: false, answered: [] });
  openSpace(0);
});

it("pose la première question qui reste, et compte ce qui est fait", async () => {
  renderSections(useStartRubric, "Premiers pas");
  expect(await question("Qui fait réfléchir Alfred ?")).toBeVisible();
  // Chaque agent dit la seule chose à faire.
  expect(screen.getByRole("list", { name: "Qui fait réfléchir Alfred ?" })).toHaveTextContent(
    /Claude Code.*Codex.*OpenCode/,
  );
  await waitFor(() =>
    expect(useStartProgress.getState()).toMatchObject({
      progress: { space: snapshotPath, done: 1, total: 5 },
      finished: false,
    }),
  );
  expect(doneSteps()).toEqual(["Votre espace"]);
});

it("« Sur cet ordinateur » : l’IA est déjà ici, rien n’est écrit, la réponse est gardée", async () => {
  const user = userEvent.setup();
  useHarnesses.setState({ probes: { claude: ready(true), codex: ready(false), opencode: ready(false) } });
  renderSections(useStartRubric, "Premiers pas");
  expect(await question("Où travaille l’IA ?")).toBeVisible();
  await user.click(await screen.findByRole("button", { name: "Sur cet ordinateur" }));
  expect(await question("Que voulez-vous faire en premier ?")).toBeVisible();
  expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "ai.setProvider")).toBe(false);
  expect(JSON.parse(localStorage.getItem("alfred.premiers-pas") ?? "{}")).toMatchObject({ answered: ["ai"] });
});

it("« En ligne » ne met rien en ligne : le service se choisit dans Modèles", async () => {
  const user = userEvent.setup();
  useHarnesses.setState({ probes: { claude: ready(true), codex: ready(false), opencode: ready(false) } });
  renderSections(useStartRubric, "Premiers pas");
  await user.click(await screen.findByRole("button", { name: "En ligne" }));
  expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "ai.setProvider")).toBe(false);
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modeles:autres");
  expect(useStartProgress.getState().answered).toEqual([]);
});

it("un module proposé s’installe d’un clic ; ceux de l’espace ne sont pas proposés", async () => {
  const user = userEvent.setup();
  useHarnesses.setState({ probes: { claude: ready(true), codex: ready(false), opencode: ready(false) } });
  useStartProgress.setState({ answered: ["ai"] });
  useModules.setState({ catalog: [entry("devis", "Devis"), entry("agenda", "Agenda")] });
  renderSections(useStartRubric, "Premiers pas");
  await user.click(await screen.findByRole("button", { name: /^Agenda/ }));
  expect(useInstall.getState().entry?.module.id).toBe("agenda");
});

it("tout fait : « À votre service. », et l’entrée partira à la prochaine ouverture", async () => {
  const user = userEvent.setup();
  openSpace(2);
  useHarnesses.setState({ probes: { claude: ready(true), codex: ready(false), opencode: ready(true) } });
  providers = {
    ...{ service: null, default: { mode: "local", effective: "local", host: null } },
    providers: [{ capability: "llm", mode: "remote" }],
  };
  renderSections(useStartRubric, "Premiers pas");
  // Une place déjà choisie pour un travail : la question de l’IA ne se pose plus.
  expect(await question("Où garder une copie, en cas de panne ?")).toBeVisible();
  await user.click(await screen.findByRole("button", { name: "Plus tard" }));
  expect(await screen.findByText("À votre service.")).toBeVisible();
  await waitFor(() => expect(useStartProgress.getState()).toMatchObject({ finished: true, answered: ["copy"] }));
  await user.click(screen.getByRole("button", { name: "Parler à Alfred" }));
  expect(useShell.getState().view).toEqual({ kind: "agent" });
});

it("une étape faite se revoit, puis « Continuer » ramène à celle qui reste", async () => {
  const user = userEvent.setup();
  renderSections(useStartRubric, "Premiers pas");
  await question("Qui fait réfléchir Alfred ?");
  await user.click(screen.getByRole("button", { name: /Votre espace/ }));
  expect(await question("Où ranger vos pages et vos données ?")).toBeVisible();
  expect(screen.getByRole("button", { name: "Ouvrir un dossier" })).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Continuer" }));
  expect(await question("Qui fait réfléchir Alfred ?")).toBeVisible();
});

it("un cœur qui ne répond jamais : la question s’affiche, rien n’est supposé ni compté", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  useHarnesses.setState({ probes: {} });
  localStorage.removeItem("alfred.agents.installed");
  renderSections(useStartRubric, "Premiers pas");
  expect(await question("Qui fait réfléchir Alfred ?")).toBeVisible();
  expect(doneSteps()).toEqual(["Votre espace"]);
  expect(useStartProgress.getState().progress).toBeUndefined();
});

it("une lecture en échec le dit, avec « Réessayer »", async () => {
  const user = userEvent.setup();
  let fails = true;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ai.providers") {
      if (fails) throw new Error("Cœur injoignable");
      return providers;
    }
    if (command === "backups.settings") return backupSettings;
    throw new Error("absent du test");
  });
  useHarnesses.setState({ probes: { claude: ready(true), codex: ready(false), opencode: ready(false) } });
  renderSections(useStartRubric, "Premiers pas");
  expect(await screen.findByText("Cœur injoignable")).toBeInTheDocument();
  fails = false;
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  expect(await screen.findByRole("button", { name: "Sur cet ordinateur" })).toBeInTheDocument();
});

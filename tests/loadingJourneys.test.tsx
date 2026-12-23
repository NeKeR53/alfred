/**
 * Parcours de chargement (CLAUDE.md, « UI d’abord, asynchrone par défaut ») : application entière contre le faux
 * backend, avec un cœur ou un service muet, en erreur, ou un gros volume. L’écran s’affiche et répond, et chaque
 * parcours tient dans un budget d’appels. Un budget ne se relève pas.
 */
import "./support/dom";
import { act, configure, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { App } from "../src/App";
import { useHarnesses } from "../src/features/agent/harness";
import { resetCreatorStatus, useCreatorStatus } from "../src/features/modules/page/creatorStatus";
import { useModulesPage } from "../src/features/modules/page/open";
import { resetModules, useModules } from "../src/features/modules/store";
import { statesStore } from "../src/features/states/store";
import { useBadges } from "../src/shell/badges";
import { handleFrameRequest } from "../src/shell/frameBridge";
import { resetOpenViews } from "../src/shell/openViews";
import { clearPageMemory } from "../src/shell/pageMemory";
import { useShell } from "../src/shell/store";
import { type Call, FakeBackend, type FakeModule } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { compileRubrics } from "./support/settings";
import { findNavigation } from "./support/shell";

beforeAll(compileRubrics, 60_000);

afterEach(() => {
  source ??= (globalThis.EventSource as unknown as { instances: unknown[] }).instances[0];
});

/** Un état tenu à jour par un module, comme le cœur le décrit. */
const refresher = () => ({
  ...{ key: "suivi/tickets|", state: "suivi/tickets", description: "Tickets ouverts", params: {}, instance: "" },
  ...{ examples: false, subscribers: ["page suivi/taches"], every: 60, incremental: false, mode: "subscribed" },
  ...{ function: "lire", running: false, runs: 1, lastRunAt: Date.now(), lastError: null, failures: 0, maxAge: 900 },
});

const settled = (ms = 400) => act(() => new Promise<void>((resolve) => setTimeout(resolve, ms)));
const key = ({ command, args }: Call) => `${command} ${JSON.stringify(args)}`;
const footer = () => within(screen.getByRole("treegrid", { name: "Navigation du bas" }));

// Poste ou CI chargés : le parcours attend plus longtemps, ses budgets ne bougent pas.
configure({ asyncUtilTimeout: 10_000 });
vi.setConfig({ testTimeout: 60_000 });

/** Le faux backend, dont certaines commandes ne répondent jamais ou échouent. */
function backendWith(
  choose: { mute?: (call: Call) => boolean; fail?: (call: Call) => boolean },
  modules: FakeModule[],
) {
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", modules);
  // `native.ts` n’ouvre sa source d’événements qu’une fois : elle suit chaque nouveau faux backend du fichier.
  const bridge = globalThis.EventSource as unknown as { instances: unknown[] };
  if (source) bridge.instances = [source];
  const answer = backend.invoke.bind(backend);
  backend.invoke = async (command, args) => {
    const call = { command, args };
    if (choose.mute?.(call)) {
      backend.calls.push(call);
      return new Promise(() => undefined);
    }
    if (choose.fail?.(call)) {
      backend.calls.push(call);
      await new Promise((resolve) => setTimeout(resolve, 10));
      throw new Error("disque illisible");
    }
    return answer(command, args);
  };
  return backend;
}

let source: unknown;

beforeEach(() => {
  resetModules();
  resetOpenViews();
  clearPageMemory();
  useShell.setState({ ...useShell.getInitialState(), profile: "creator" }, true);
  useBadges.setState({ counts: {} });
});

it("réseau, agents et partage muets : espace, page, modules, activité et réglages s’affichent et répondent", async () => {
  // Muet : ce qui joint un service ou lance un processus, et une lecture du cœur par écran.
  const mute = ({ command, args }: Call) =>
    (command === "marketplace.updates" && args.refresh === true) ||
    [
      "agents.probe",
      "clients.test",
      "python.envs",
      "marketplace.publications",
      "automations.list",
      "modules.setup",
    ].includes(command) ||
    (command === "settings.get" && String(args.key).startsWith("appearance."));
  const backend = backendWith({ mute }, builtModules());
  // Agent trouvé au lancement précédent : son entrée et sa page n’attendent pas que chaque CLI réponde.
  useHarnesses.setState({ probes: {} });
  localStorage.setItem("alfred.agents.installed", JSON.stringify(["claude"]));
  backend.handlers["states.overview"] = () => ({ refreshers: [refresher()] });
  const user = userEvent.setup();
  render(<App />);
  const navigation = await findNavigation();
  expect(await within(navigation).findByRole("row", { name: "Suivi" })).toBeVisible();
  // Alfred, en tête de la section Agents (AP-15), même quand agents et partage ne répondent pas.
  expect(within(screen.getByRole("treegrid", { name: "Agents" })).getByRole("row", { name: "Alfred" })).toBeVisible();
  expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();

  // Démarrage : un budget, et aucune lecture identique répétée.
  await settled();
  const startup = backend.calls.map(key);
  const repeated = startup.filter((call, index) => startup.indexOf(call) !== index);
  expect(repeated.filter((call) => !/^settings\.get .*(spaces\.recent|agents\.titling)/.test(call))).toEqual([]);
  expect(startup.length, startup.join("\n")).toBeLessThanOrEqual(STARTUP_BUDGET);

  // Une page dont le module ne demande aucun compte n’attend pas l’état de configuration.
  await user.click(within(navigation).getByRole("row", { name: "Suivi" }));
  expect(await screen.findByTitle("Tâches")).toBeVisible();

  // Création → tableau de bord : ce que le cœur sait, sans attendre les marketplaces ni Python.
  await user.click(footer().getByRole("row", { name: "Création" }));
  expect(
    await within(await screen.findByRole("grid", { name: "Modules développés ici" })).findByRole("row", {
      name: "Suivi",
    }),
  ).toBeVisible();
  expect(useModules.getState().accounts).toBeDefined();
  expect(useModules.getState().checking).toBe(true);

  // Activité : les états arrivent sans les automatisations ; tant qu’elles manquent, « rien » n’est pas affirmé.
  await user.click(footer().getByRole("row", { name: "Activité" }));
  await settled();
  expect(await screen.findByRole("heading", { name: "Tickets ouverts" })).toBeVisible();
  act(() => statesStore.set({ refreshers: [], freshness: [] }));
  expect(screen.queryByText("Rien ne tourne seul")).toBeNull();
  expect(screen.getByRole("button", { name: "Nouvelle automatisation" })).toBeVisible();

  // Le thème choisi ici l’emporte sur la préférence qui n’est pas encore arrivée.
  act(() => useShell.getState().setTheme("dark"));
  expect(document.documentElement.dataset.theme).toBe("dark");
  await user.click(screen.getByRole("button", { name: "Réglages" }));
  expect(await screen.findByRole("dialog", { name: /Réglages/ })).toBeVisible();
});

it("préférences et compteurs illisibles : rien n’est perdu, rien n’est écrasé, la panne n’est pas une absence", async () => {
  let failing = true;
  const fail = ({ command }: Call) =>
    failing && ["settings.get", "badges.list", "menuZones.list", "marketplace.publications"].includes(command);
  const backend = backendWith({ fail }, builtModules());
  render(<App />);
  // Une préférence illisible n’empêche pas d’ouvrir l’espace, et n’est pas un premier démarrage.
  const navigation = await findNavigation();
  expect(await within(navigation).findByRole("row", { name: "Suivi" })).toBeVisible();
  expect(useShell.getState().startupError).toBeNull();

  // Rien ne s’enregistre par-dessus ce qui n’a pas pu être lu.
  act(() => useShell.getState().showView("suivi/principal", "suivi/taches#42", "suivi/taches"));
  const page = { kind: "page", module: "suivi", reference: "suivi/taches" } as const;
  await handleFrameRequest(page, "shell.state.set", { key: "alfred.ordre", value: ["a"] });
  await settled();
  const written = backend.calls.filter((call) => call.command === "settings.set").map((call) => String(call.args.key));
  expect(written.filter((name) => /^(spaces\.recent|shell\.(views:|pageLayouts))/.test(name))).toEqual([]);

  // Un compteur reçu pendant une relecture qui échoue ensuite reste à l’écran.
  act(() => useShell.setState((state) => ({ snapshot: state.snapshot && { ...state.snapshot, path: "/autre" } })));
  act(() => backend.emit("badges:changed", { "suivi/taches": 3 }));
  await settled(50);
  expect(useBadges.getState().counts).toEqual({ "suivi/taches": 3 });

  // Les modules lus restent, la panne de l’une de leurs parties se voit, puis disparaît.
  await vi.waitFor(() => expect(useModules.getState().overview?.length).toBe(2), { timeout: 10_000 });
  await vi.waitFor(() => expect(useModules.getState().failures.publications).toBe("disque illisible"), {
    timeout: 10_000,
  });
  failing = false;
  await act(() => useModules.getState().reload());
  expect(useModules.getState().error).toBeUndefined();
});

it("tableau de bord du créateur : git, tests et check muets, une ligne par module, la page répond", async () => {
  const mute = ({ command }: Call) => ["modules.creatorStatus", "functions.tests", "modules.check"].includes(command);
  const backend = backendWith({ mute }, builtModules());
  useModulesPage.setState({ tab: "dashboard", opened: null });
  resetCreatorStatus();
  const user = userEvent.setup();
  render(<App />);
  await findNavigation();
  await user.click(await footer().findByRole("row", { name: "Création" }));
  // Les lignes viennent de l’espace et de la fiche des modules : elles n’attendent ni git ni les tests.
  const table = await screen.findByRole("grid", { name: "Modules développés ici" });
  const suivi = await within(table).findByRole("row", { name: /^Suivi/ });
  expect(within(table).getByRole("row", { name: /^Notes/ })).toBeVisible();
  // Le tableau ne lit pas git : seule la page d’un module le fait, en une lecture pour tous les modules.
  expect(backend.calls.filter((call) => call.command === "modules.creatorStatus")).toHaveLength(0);
  await user.click(within(suivi).getAllByRole("gridcell")[0] as HTMLElement);
  expect(await screen.findByRole("heading", { level: 1, name: "Suivi" })).toBeVisible();
  await waitFor(() => expect(backend.calls.filter((call) => call.command === "modules.creatorStatus")).toHaveLength(1));
  // check muet : le bouton le dit en cours, la page répond toujours.
  // Les actions du module viennent avec la fiche des modules, lue en arrière-plan.
  await user.click(await screen.findByRole("button", { name: "Plus d'actions" }, { timeout: 3000 }));
  await user.click(await screen.findByRole("menuitem", { name: "Vérifier le module" }));
  // Le « … » attend la fin de check : il montre son chargement, et Alfred garde la vérification en cours.
  expect(await screen.findByRole("button", { name: "Plus d'actions Chargement…" })).toBeVisible();
  expect(useCreatorStatus.getState().checks.suivi?.running).toBe(true);
  // La page répond : Réglages › Modules s’ouvre, check toujours en cours.
  await user.click(screen.getByRole("button", { name: "Réglages" }));
  await user.click(await screen.findByRole("button", { name: "Modules" }));
  expect(await screen.findByRole("heading", { level: 1, name: "Modules" })).toBeVisible();
});

it("gros volume et rafale : le menu s’affiche, et une rafale continue se relit peu, sans être repoussée", async () => {
  const modules = Array.from({ length: 80 }, (_, index) => ({
    id: `m${index}`,
    name: `Module ${index}`,
    sections: [{ id: "principal", label: `Section ${index}` }],
    pages: Array.from({ length: 4 }, (_, page) => ({
      id: `p${page}`,
      title: `Page ${index}.${page}`,
      placement: { kind: "tab" as const, section: "principal" },
    })),
    functions: [],
  }));
  const backend = backendWith({}, modules);
  const user = userEvent.setup();
  render(<App />);
  const navigation = await findNavigation();
  expect(await within(navigation).findByRole("row", { name: "Section 79" })).toBeInTheDocument();
  await settled();

  // L’agent écrit sans arrêt pendant 1,8 s : l’espace se relit au moins une fois avant la fin, et quelques fois au plus.
  backend.calls.length = 0;
  const began = performance.now();
  for (let index = 0; index < 60; index++) {
    backend.emit("space:changed");
    await new Promise((resolve) => setTimeout(resolve, 30));
  }
  const during = backend.calls.filter((call) => call.command === "space.snapshot").length;
  expect(during).toBeGreaterThanOrEqual(1);
  await settled(600);
  // Une relecture par seconde au plus, et celle du retour au calme.
  const most = Math.ceil((performance.now() - began) / 1_000) + 1;
  for (const command of ["space.snapshot", "modules.overview", "automations.list"]) {
    const reads = backend.calls.filter((call) => call.command === command).length;
    expect(reads, command).toBeGreaterThanOrEqual(1);
    expect(reads, command).toBeLessThanOrEqual(most);
  }
  // La fenêtre répond.
  await user.click(footer().getByRole("row", { name: "Activité" }));
  expect(await screen.findByRole("heading", { level: 1, name: "Activité" })).toBeVisible();
});

/** Appels du démarrage, espace rouvert, page Agent affichée. */
const STARTUP_BUDGET = 50;

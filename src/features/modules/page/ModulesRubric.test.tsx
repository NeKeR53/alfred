/**
 * Réglages › Modules. Installés : une tuile par module, ceux qui attendent un geste d’abord. Découvrir : un morceau par
 * source. Une source muette laisse voir ce qui est installé et ce que proposent les autres.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react";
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

import { SocleProvider } from "socle-ui";
import { invoke, onNativeEvent } from "../../../lib/native";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";
import { InstallPanel, useInstall } from "../../setup/install";
import { useOnboarding } from "../../setup/Onboarding";
import { renderSections } from "../../space/sections.test-helper";
import { type UpdatePolicies, usePolicies } from "../../updates/policy";
import { useModules } from "../store";
import { useDiscoverView, useInstalledView } from "./ModulesRubric";
import { useModulesPage } from "./open";

let calls: Array<{ command: string; args: Record<string, unknown> }>;
let moduleInstall: () => Promise<unknown>;
let policies: UpdatePolicies;

const equipe = { id: "equipe", name: "Équipe", url: "https://git.example/equipe.git", addedAt: "" };
const perso = { id: "perso", name: "Perso", url: "https://git.example/perso.git", addedAt: "" };

const overview = (id: string, name: string, more = {}) => ({
  module: id,
  name,
  version: "1.0.0",
  description: "",
  readOnly: false,
  hidden: false,
  origin: { kind: "marketplace", name: "Équipe", pinned: false, edited: false },
  setup: { ready: true, left: 0, total: 0 },
  update: null,
  publications: [],
  share: null,
  status: { label: "Actif", tone: "success" },
  ...more,
});
const offer = (marketplace: typeof equipe, id: string, name: string, more = {}) => ({
  key: `${marketplace.id}/${id}`,
  marketplace: marketplace as never,
  module: { id, name, version: "1.2.0", ...more },
});

beforeEach(() => {
  calls = [];
  policies = { marketplaces: {}, modules: {}, skills: {} };
  // L’installation d’un module ne finit pas : le panneau « Installation en cours » reste affiché.
  moduleInstall = () => new Promise(() => {});
  usePolicies.setState({ policies: undefined, failure: undefined });
  useInstall.setState({ entry: null, failure: null, shown: false });
  useOnboarding.setState({ module: null, start: "resume" });
  useShell.setState({
    snapshot: { path: "/espace", modules: [], sections: [], functions: [], pages: [] } as never,
    view: { kind: "modules" },
  });
  useModulesPage.setState({ tab: "modules", opened: null, offer: null, skills: null, accounts: null });
  useModules.setState({
    overview: [overview("factures", "Factures PDF"), overview("agenda", "Agenda")] as never,
    updates: [],
    failures: {},
    sources: {},
    marketplaces: [equipe] as never,
    catalog: [
      offer(equipe, "factures", "Factures PDF", { installed: "1.0.0" }),
      offer(equipe, "bonjour", "Bonjour", { description: "Salue" }),
    ],
  });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    if (command === "marketplace.install") return moduleInstall();
    if (command.endsWith("pdates")) return [];
    if (command === "updatePolicy.get") return policies;
    if (command === "updatePolicy.set") {
      const { kind, id, policy } = args as { kind: string; id: string; policy: string | null };
      if (policy) policies.marketplaces[`${kind}:${id}`] = policy as never;
      else delete policies.marketplaces[`${kind}:${id}`];
      return structuredClone(policies);
    }
    return null;
  });
});

const installed = () => renderSections(useInstalledView, "Modules");
/** Découvrir, avec le panneau d’installation que l’app monte à côté. */
const discover = () => {
  const view = renderSections(useDiscoverView, "Modules");
  render(
    <SocleProvider>
      <InstallPanel />
    </SocleProvider>,
  );
  return view;
};
const tiles = (name: string) =>
  [...screen.getByRole("list", { name }).children].map((tile) => tile.textContent?.trim() ?? "");
const tile = (name: string) => screen.getByText(name).closest("li") as HTMLElement;

it("Installés : une tuile par module, dans l’ordre des noms ; elle ouvre la page du module", async () => {
  const user = userEvent.setup();
  installed();
  expect(tiles("Modules installés")).toEqual(["Agenda", "Factures PDF"]);
  await user.click(screen.getByRole("button", { name: "Factures PDF" }));
  expect(useShell.getState().view.kind).toBe("settings");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:factures");
});

it("Installés : un réglage à finir passe devant, et « Finir » le reprend", async () => {
  const user = userEvent.setup();
  useModules.setState({
    overview: [
      overview("agenda", "Agenda"),
      overview("factures", "Factures PDF", { setup: { ready: false, left: 2, total: 3 } }),
    ] as never,
  });
  installed();
  expect(tiles("Modules installés")[0]).toContain("Factures PDF");
  await user.click(within(tile("Factures PDF")).getByRole("button", { name: /Finir/ }));
  expect(useOnboarding.getState()).toMatchObject({ module: "factures", start: "resume" });
  // Le bouton n’ouvre pas la page du module.
  expect(useShell.getState().view.kind).toBe("modules");
});

it("Installés : une mise à jour se fait depuis la tuile ; un module coupé n’attend rien", () => {
  useModules.setState({
    overview: [
      overview("factures", "Factures PDF"),
      overview("agenda", "Agenda", { hidden: true, setup: { ready: false, left: 1, total: 1 } }),
    ] as never,
    updates: [{ module: "factures", available: "2.0.0", blocked: null, major: true }] as never,
  });
  installed();
  expect(within(tile("Factures PDF")).getByRole("button", { name: /Mettre à jour/ })).toBeInTheDocument();
  expect(within(tile("Agenda")).getAllByRole("button")).toHaveLength(1);
});

it("Installés : aucun module mène à Découvrir ; une lecture en échec ne passe pas pour « aucun »", async () => {
  const user = userEvent.setup();
  useModules.setState({ overview: [] });
  const { unmount } = installed();
  await user.click(screen.getByRole("button", { name: "En choisir un" }));
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modules:decouvrir");
  unmount();
  useModules.setState({ overview: undefined, failures: { overview: "alfred.json illisible" } });
  installed();
  expect(screen.getByText("alfred.json illisible")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "En choisir un" })).toBeNull();
});

it("Découvrir : ce qui n’est pas installé, par source ; un clic installe", async () => {
  const user = userEvent.setup();
  discover();
  expect(screen.getByRole("heading", { name: "Équipe" })).toBeInTheDocument();
  expect(tiles("Ce que propose Équipe")).toHaveLength(1);
  await user.click(within(tile("Bonjour")).getByRole("button", { name: /Installer/ }));
  const panel = await screen.findByRole("dialog", { name: "Installation de Bonjour" });
  expect(within(panel).getByText("Installation de Bonjour en cours…")).toBeInTheDocument();
  expect(calls.filter((call) => call.command === "marketplace.install").map((call) => call.args)).toEqual([
    { marketplace: "equipe", module: "bonjour", version: "1.2.0" },
  ]);
});

it("Découvrir : une installation en échec le dit, et « Réessayer » la relance", async () => {
  const user = userEvent.setup();
  moduleInstall = async () => {
    throw new Error("Le dépôt « Équipe » ne répond pas.");
  };
  discover();
  await user.click(within(tile("Bonjour")).getByRole("button", { name: /Installer/ }));
  const panel = await screen.findByRole("dialog", { name: "Installation de Bonjour" });
  expect(await within(panel).findByText(/Le dépôt « Équipe » ne répond pas/)).toBeInTheDocument();
  expect(useOnboarding.getState().module).toBeNull();
  moduleInstall = async () => null;
  await user.click(within(panel).getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(useOnboarding.getState()).toMatchObject({ module: "bonjour", start: "first" }));
});

it("Découvrir : deux modules du même nom se distinguent ; proposé par deux sources, un module n’a qu’une tuile", () => {
  useModules.setState({
    marketplaces: [equipe, perso] as never,
    catalog: [
      offer(equipe, "atlassian", "Atlassian"),
      offer(equipe, "atls", "Atlassian"),
      offer(perso, "atls", "Atlassian"),
      offer(perso, "photos", "Photos"),
    ],
  });
  discover();
  expect(screen.getAllByText("Atlassian (atls)")).toHaveLength(1);
  expect(screen.getByText("Atlassian (atlassian)")).toBeInTheDocument();
  expect(tiles("Ce que propose Perso")).toHaveLength(1);
});

it("Découvrir : la tuile ouvre la fenêtre du module, qui l’installe ou se ferme", async () => {
  const user = userEvent.setup();
  discover();
  await user.click(screen.getByRole("button", { name: "Bonjour" }));
  const window = await screen.findByRole("dialog", { name: /Bonjour/ });
  expect(within(window).getByText("Salue")).toBeVisible();
  await user.click(within(window).getByRole("button", { name: "Installer" }));
  expect(await screen.findByRole("dialog", { name: "Installation de Bonjour" })).toBeVisible();
  expect(useModulesPage.getState().offer).toBeNull();
});

it("Découvrir : une source muette le dit chez elle ; les autres gardent ce qu’elles proposent", () => {
  useModules.setState({
    marketplaces: [{ ...equipe, error: "dépôt injoignable" }, perso] as never,
    catalog: [offer(perso, "photos", "Photos")],
  });
  discover();
  expect(screen.getByText("Cette source ne répond pas. Vos modules marchent.")).toBeVisible();
  expect(screen.getByText("dépôt injoignable")).toBeVisible();
  expect(screen.getByRole("button", { name: "Réessayer" })).toBeVisible();
  expect(screen.getByText("Photos")).toBeInTheDocument();
});

it("Découvrir : le cœur ne répond jamais, chaque source garde sa place et attend", () => {
  useModules.setState({ catalog: undefined });
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  discover();
  expect(screen.getByRole("heading", { name: "Équipe" })).toBeInTheDocument();
  expect(screen.queryByText("Tout ce qu’elle propose est déjà chez vous")).toBeNull();
});

it("Découvrir : une source dit comment ses modules se mettent à jour, se copie et se retire", async () => {
  const user = userEvent.setup();
  discover();
  await user.click(screen.getByRole("button", { name: /Ses modules attendent votre clic/ }));
  await user.click(await screen.findByRole("menuitemradio", { name: "Ses modules se mettent à jour seuls" }));
  expect(calls).toContainEqual({
    command: "updatePolicy.set",
    args: { scope: "marketplace", kind: "modules", id: "equipe", policy: "auto" },
  });
  await user.click(screen.getByRole("button", { name: "Copier le lien" }));
  await waitFor(async () => expect(await navigator.clipboard.readText()).toBe(equipe.url));
  await user.click(screen.getByRole("button", { name: "Plus d'actions" }));
  await user.click(await screen.findByRole("menuitem", { name: "Retirer la source" }));
  const question = await screen.findByRole("alertdialog", { name: "Retirer Équipe ?" });
  expect(calls.map((call) => call.command)).not.toContain("marketplace.remove");
  await user.click(within(question).getByRole("button", { name: "Retirer" }));
  await waitFor(() => expect(calls.map((call) => call.command)).toContain("marketplace.remove"));
});

it("Découvrir : aucune source propose d’en ajouter une", async () => {
  const user = userEvent.setup();
  useModules.setState({ marketplaces: [], catalog: [] });
  discover();
  expect(screen.getByText("Une source propose des modules à installer.")).toBeVisible();
  await user.click(screen.getAllByRole("button", { name: "Ajouter une source" })[0] as HTMLElement);
  expect(await screen.findByRole("dialog")).toBeInTheDocument();
  act(() => useModulesPage.setState({ offer: null }));
});

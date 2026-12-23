/**
 * Réglages › Modules : Installés liste les modules installés, avec leur état et leurs gestes (reprendre, lancer la
 * configuration, réglages, désinstaller) ; Découvrir, ceux à installer d’un clic, puis les marketplaces, dont les modules
 * s’installent de même dans leur fenêtre. Skills liste les skills et ce que les marketplaces de skills proposent. Un marketplace injoignable laisse les listes afficher ce qui est installé.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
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

import { SettingsPage, type SettingsSection, SocleProvider } from "socle-ui";
import { invoke, onNativeEvent } from "../../../lib/native";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";
import { useDiscoverSections, useInstalledSections } from "../../settings/rubrics/modules";
import { InstallPanel, useInstall } from "../../setup/install";
import { useOnboarding } from "../../setup/Onboarding";
import { useApm } from "../../skills/apm";
import { type SkillsList, useSkills } from "../../skills/store";
import { pressRowAction } from "../../space/sections.test-helper";
import { type UpdatePolicies, usePolicies } from "../../updates/policy";
import { useModules } from "../store";
import { closeModule, useModulesDetail, useModulesPage } from "./open";
import { PluginsRubric } from "./PluginsSettings";
import { useSkillsTab } from "./SkillsTab";

let calls: Array<{ command: string; args: Record<string, unknown> }>;
let skills: SkillsList;
let installReply: () => Promise<unknown>;
let moduleInstall: () => Promise<unknown>;
let policies: UpdatePolicies;

const equipe = {
  id: "equipe",
  name: "Équipe",
  url: "https://git.example/equipe.git",
  addedAt: "",
  lastChecked: "2026-12-12T10:00:00Z",
};
const outils = {
  name: "outils",
  url: "https://github.com/acme/outils",
  plugins: [{ name: "docs", description: "Documents de bureau", skills: ["pptx", "xlsx"], install: "docs@outils" }],
};

function Tab({ use }: { use: () => { main: ReactNode; detail: ReactNode } }) {
  const { main, detail } = use();
  return (
    <>
      {main}
      <aside aria-label="Fiche">{detail}</aside>
    </>
  );
}

/** La rubrique Modules, avec ses deux onglets ; l’onglet ouvert suit `useModulesPage.tab`, comme dans les Réglages. */
function ModulesRubric({ tab, sections }: { tab: "modules" | "catalog"; sections: SettingsSection[] }) {
  return (
    <SettingsPage
      groups={[
        {
          id: "space",
          categories: [
            {
              id: "modules",
              label: "Modules",
              icon: null,
              tabs: [
                { id: "modules", label: "Installés" },
                { id: "catalog", label: "Découvrir" },
              ],
              activeTab: tab,
              onTabChange: (next) => useModulesPage.setState({ tab: next as "modules" | "catalog" }),
              sections,
            },
          ],
        },
      ]}
    />
  );
}
const Installed = () => <ModulesRubric tab="modules" sections={useInstalledSections()} />;
const Discover = () => <ModulesRubric tab="catalog" sections={useDiscoverSections()} />;

/** Modules, Skills et Comptes comme les Réglages les montent : la vue ouverte (`useModulesPage.tab`). */
function Extensions() {
  const tab = useModulesPage((state) => state.tab);
  if (tab === "dashboard") return null;
  if (tab === "modules") return <Installed />;
  return tab === "catalog" ? <Discover /> : <PluginsRubric tab={tab} />;
}

/** Les Extensions, avec le panneau d’installation que l’app monte à côté de l’onboarding. */
const showExtensions = () =>
  render(
    <SocleProvider>
      <Extensions />
      <InstallPanel />
    </SocleProvider>,
  );

const show = (use: () => { main: ReactNode; detail: ReactNode }) =>
  render(
    <SocleProvider>
      <Tab use={use} />
    </SocleProvider>,
  );

const overview = (id: string, name: string) => ({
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
});

beforeEach(() => {
  calls = [];
  policies = { marketplaces: {}, modules: {}, skills: {} };
  usePolicies.setState({ policies: undefined, failure: undefined });
  installReply = async () => ({ skills: ["pptx"], hidden: [] });
  // L’installation d’un module ne finit pas : le panneau « Installation en cours » reste affiché.
  moduleInstall = () => new Promise(() => {});
  useInstall.setState({ entry: null, failure: null, shown: false });
  useOnboarding.setState({ module: null, start: "resume" });
  skills = {
    space: [
      {
        name: "xlsx",
        dir: "/espace/.alfred/apm/.agents/skills/xlsx",
        path: "/espace/.alfred/apm/.agents/skills/xlsx/SKILL.md",
        active: true,
        inSpace: false,
        source: "APM",
        marketplace: "outils",
      },
    ],
    local: [],
  };
  useShell.setState({
    snapshot: {
      path: "/espace",
      modules: [
        {
          id: "factures",
          name: "Factures PDF",
          version: "1.0.0",
          description: "",
          readOnly: true,
          origin: null,
          hidden: false,
          requires: [],
          requiredBy: [],
          pages: 0,
          functions: 0,
          clients: [],
          webhooks: [],
          schedules: [],
        },
      ],
      sections: [],
      functions: [],
      pages: [],
    } as never,
    view: { kind: "modules" },
  });
  useModulesPage.setState({ tab: "modules", opened: null, offer: null, catalog: null, skills: null, accounts: null });
  useModules.setState({
    overview: [overview("factures", "Factures PDF")] as never,
    marketplaces: [equipe] as never,
    catalog: [
      {
        key: "equipe/factures",
        marketplace: equipe as never,
        module: { id: "factures", name: "Factures PDF", version: "1.0.0", installed: "1.0.0" },
      },
      {
        key: "equipe/bonjour",
        marketplace: equipe as never,
        module: { id: "bonjour", name: "Bonjour", version: "1.2.0", description: "Salue", skill: "bonjour" },
      },
    ],
  });
  useApm.setState({
    status: { installed: true, uv: true, tokens: {} as never, updates: { pending: [], kept: [], checkedAt: null } },
    marketplaces: [outils],
    marketplacesFailure: undefined,
  });
  useSkills.setState({ list: skills, failure: undefined });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    if (command === "skillsApm.install") return installReply();
    if (command === "marketplace.install") return moduleInstall();
    if (command === "updatePolicy.get") return policies;
    if (command === "folders.list") return [];
    if (command === "updatePolicy.set") {
      const { scope, kind, id, policy } = args as { scope: string; kind?: string; id: string; policy: string | null };
      const map =
        scope === "marketplace" ? policies.marketplaces : scope === "module" ? policies.modules : policies.skills;
      const key = scope === "marketplace" ? `${kind}:${id}` : id;
      if (policy) map[key] = policy as never;
      else delete map[key];
      return structuredClone(policies);
    }
    if (command === "skills.list") return skills;
    if (command === "skills.setActive") return null;
    if (command === "skills.read") return { body: "", truncated: false, files: [], complete: true };
    if (command === "skillsApm.status") return useApm.getState().status;
    if (command === "skillsApm.marketplaces") return { installed: true, marketplaces: useApm.getState().marketplaces };
    return null;
  });
});

const gridRows = (name: RegExp) =>
  // `hidden` : une fenêtre ouverte cache la liste aux lecteurs d’écran, ses lignes restent lisibles.
  within(screen.getByRole("grid", { name, hidden: true }))
    .getAllByRole("row", { hidden: true })
    .slice(1)
    .map((row) => row.textContent ?? "");

const installedList = () => screen.findByRole("region", { name: "Installés" });
/** Onglet Découvrir, ouvert par son nom s’il ne l’est pas. */
const discoverList = async () => {
  const tab = await screen.findByRole("tab", { name: "Découvrir" });
  if (tab.getAttribute("aria-selected") !== "true") await userEvent.setup().click(tab);
  return screen.findByRole("region", { name: "À découvrir dans vos marketplaces" });
};

it("Modules : les installés avec leur état, puis ceux à découvrir ; un clic installe", async () => {
  const user = userEvent.setup();
  showExtensions();
  const installed = await installedList();
  expect(within(installed).getByText("Factures PDF")).toBeInTheDocument();
  expect(within(installed).getByText("version 1.0.0 · marketplace Équipe")).toBeInTheDocument();
  expect(within(installed).getByText("À jour")).toBeInTheDocument();
  const discover = await discoverList();
  expect(await within(discover).findByText("Bonjour")).toBeInTheDocument();
  expect(within(discover).getByText("Salue")).toBeInTheDocument();
  // Un module installé n’est plus proposé ; un module proposé ne se désinstalle pas.
  expect(within(discover).queryByText("Factures PDF")).toBeNull();
  expect(within(discover).queryByRole("button", { name: "Désinstaller Bonjour" })).toBeNull();
  expect(screen.queryByRole("switch")).toBeNull();
  // Un clic installe tout de suite : ni fenêtre d’accès, ni détail ; le panneau « Installation en cours ».
  await pressRowAction(user, "Bonjour", "Installer Bonjour");
  const panel = await screen.findByRole("dialog", { name: "Installation de Bonjour" });
  expect(within(panel).getByText("Installation de Bonjour en cours…")).toBeInTheDocument();
  expect(calls.filter((call) => call.command === "marketplace.install").map((call) => call.args)).toEqual([
    { marketplace: "equipe", module: "bonjour", version: "1.2.0" },
  ]);
  expect(screen.queryByRole("dialog", { name: /Importer/ })).toBeNull();
});

it("Modules : un réglage à finir se signale, et son bouton le reprend", async () => {
  const user = userEvent.setup();
  useModules.setState({
    overview: [{ ...overview("factures", "Factures PDF"), setup: { ready: false, left: 2, total: 3 } }] as never,
  });
  showExtensions();
  const installed = await installedList();
  expect(within(installed).getByText("2 étapes à finir")).toBeInTheDocument();
  await user.click(within(installed).getByRole("button", { name: "Reprendre le réglage" }));
  expect(useOnboarding.getState()).toMatchObject({ module: "factures", start: "resume" });
});

it("Modules : une installation qui échoue le dit dans le panneau, et le module reste à installer", async () => {
  const user = userEvent.setup();
  moduleInstall = async () => {
    throw new Error("Le dépôt « Équipe » ne répond pas.");
  };
  showExtensions();
  await within(await discoverList()).findByText("Bonjour");
  await pressRowAction(user, "Bonjour", "Installer Bonjour");
  const panel = await screen.findByRole("dialog", { name: "Installation de Bonjour" });
  expect(await within(panel).findByText("Bonjour n’a pas pu être installé")).toBeInTheDocument();
  expect(within(panel).getByText(/Le dépôt « Équipe » ne répond pas/)).toBeInTheDocument();
  // Rien n’est installé : pas d’onboarding, la ligne garde son bouton « Installer ».
  expect(useOnboarding.getState().module).toBeNull();
  expect(useModules.getState().catalog?.find((entry) => entry.key === "equipe/bonjour")?.module.installed).toBeFalsy();
  // « Réessayer » relance l’installation ; elle réussit cette fois, et l’onboarding s’ouvre.
  moduleInstall = async () => null;
  await user.click(within(panel).getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(useOnboarding.getState()).toMatchObject({ module: "bonjour", start: "first" }));
  expect(screen.queryByRole("dialog", { name: "Installation de Bonjour" })).toBeNull();
  expect(calls.filter((call) => call.command === "marketplace.install")).toHaveLength(2);
});

it("Modules : « Lancer la configuration » reprend l’onboarding d’un module installé", async () => {
  const user = userEvent.setup();
  showExtensions();
  await installedList();
  await pressRowAction(user, "Factures PDF", "Lancer la configuration de Factures PDF");
  expect(useOnboarding.getState()).toMatchObject({ module: "factures", start: "resume" });
  // Le bouton n’ouvre pas la page des Réglages du module.
  expect(useShell.getState().view.kind).toBe("modules");
});

it("Modules : « Désinstaller » demande la confirmation de la désinstallation", async () => {
  const user = userEvent.setup();
  showExtensions();
  await installedList();
  await pressRowAction(user, "Factures PDF", "Désinstaller Factures PDF");
  expect(await screen.findByRole("dialog", { name: /Factures PDF/ })).toBeInTheDocument();
  expect(calls.map((call) => call.command)).not.toContain("modules.uninstall");
});

it("Modules : deux modules du même nom (Atlassian) ont chacun leur ligne, distinguée par son identifiant", async () => {
  const user = userEvent.setup();
  useModules.setState({
    catalog: ["atlassian", "atls"].map((id) => ({
      key: `equipe/${id}`,
      marketplace: equipe as never,
      module: { id, name: "Atlassian", version: "1.0.0" },
    })) as never,
  });
  showExtensions();
  const discover = await discoverList();
  expect(within(discover).getByText("Atlassian (atlassian)")).toBeInTheDocument();
  expect(within(discover).getByText("Atlassian (atls)")).toBeInTheDocument();
  await pressRowAction(user, "Atlassian (atls)", "Installer Atlassian (atls)");
  expect(await screen.findByRole("dialog", { name: "Installation de Atlassian" })).toBeVisible();
  expect(calls.find((call) => call.command === "marketplace.install")?.args).toMatchObject({ module: "atls" });
});

it("Modules : un module installé ouvre sa page des Réglages ; un module proposé, sa fiche", async () => {
  const user = userEvent.setup();
  showExtensions();
  await installedList();
  await pressRowAction(user, "Factures PDF", "Réglages du module");
  expect(useShell.getState().view.kind).toBe("settings");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:factures");
  expect(screen.queryByRole("dialog")).toBeNull();
  await within(await discoverList()).findByText("Bonjour");
  await pressRowAction(user, "Bonjour", "Voir la fiche de Bonjour");
  const offered = await screen.findByRole("dialog", { name: /Bonjour/ });
  expect(within(offered).getByText("Salue")).toBeVisible();
  await user.click(within(offered).getByRole("button", { name: "Installer" }));
  // La fiche du module se ferme ; le panneau d’installation la remplace.
  expect(await screen.findByRole("dialog", { name: "Installation de Bonjour" })).toBeVisible();
  expect(screen.queryByRole("dialog", { name: /^Bonjour/ })).toBeNull();
  act(() => closeModule());
});

it("sans choix, aucune rubrique d’Extensions n’ouvre de fenêtre ; changer de rubrique oublie le choix", async () => {
  useModules.setState({ accounts: { clients: { clients: [], needs: [], redirectUri: null }, vault: [] } as never });
  showExtensions();
  for (const tab of ["modules", "skills", "accounts", "catalog"] as const) {
    act(() => useModulesPage.setState({ tab }));
    await act(async () => new Promise((resolve) => setTimeout(resolve, 50)));
    expect(screen.queryByRole("dialog"), tab).toBeNull();
    expect(useModulesDetail.getState().detail, tab).toBeNull();
  }
  // Un marketplace choisi ouvre sa fenêtre ; une autre rubrique l’oublie : en revenant, aucune fenêtre.
  const user = userEvent.setup();
  await user.click(await screen.findByRole("row", { name: /Équipe/ }));
  expect(await screen.findByRole("dialog", { name: /Équipe/ })).toBeInTheDocument();
  act(() => useModulesPage.setState({ tab: "skills" }));
  expect(useModulesPage.getState().catalog).toBeNull();
  act(() => useModulesPage.setState({ tab: "catalog" }));
  await act(async () => undefined);
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("le catalogue ne répond jamais : Modules et Marketplaces s’affichent quand même", async () => {
  useModules.setState({ catalog: undefined });
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  showExtensions();
  expect(within(await installedList()).getByText("Factures PDF")).toBeInTheDocument();
  // « À découvrir » attend le catalogue, sans le prendre pour une liste vide.
  const discover = await discoverList();
  expect(within(discover).getByRole("status", { name: "Chargement des réglages" })).toBeInTheDocument();
  expect(within(discover).queryByText("Vos marketplaces ne proposent pas d’autre module.")).toBeNull();
  expect(await screen.findByRole("heading", { name: "Marketplaces de modules" }, { timeout: 5000 })).toBeVisible();
  expect(screen.getByRole("heading", { name: "Marketplaces de skills" })).toBeVisible();
});

it("Marketplaces : modules puis skills, une section chacune ; ni adresse ni fenêtre sans choix", async () => {
  useModulesPage.setState({ tab: "catalog" });
  showExtensions();
  await screen.findByRole("grid", { name: "Marketplaces de modules" });
  expect(gridRows(/^Marketplaces de modules/)).toEqual([expect.stringMatching(/Équipe.*2 modules/)]);
  await screen.findByRole("grid", { name: "Marketplaces de skills" });
  expect(gridRows(/^Marketplaces de skills/)).toEqual([expect.stringMatching(/outils.*2 skills/)]);
  // Ce qu’ils proposent d’abord, puis d’où cela vient.
  expect(screen.getAllByRole("heading", { level: 2 }).map((heading) => heading.textContent)).toEqual([
    "À découvrir dans vos marketplaces",
    "Marketplaces de modules",
    "Marketplaces de skills",
  ]);
  expect(screen.queryByText("https://git.example/equipe.git")).toBeNull();
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("Marketplaces : la fenêtre d’un marketplace installe un module par son icône, et désinstalle", async () => {
  const user = userEvent.setup();
  useModulesPage.setState({ tab: "catalog" });
  showExtensions();
  await user.click(await screen.findByRole("row", { name: /Équipe/ }));
  const window = await screen.findByRole("dialog", { name: /Équipe/ });
  expect(within(window).queryByRole("switch")).toBeNull();
  expect(within(window).getByRole("button", { name: "Lancer la configuration de Factures PDF" })).toBeInTheDocument();
  await user.click(within(window).getByRole("button", { name: "Désinstaller Factures PDF" }));
  expect(await screen.findByRole("dialog", { name: /Désinstaller Factures PDF|Factures PDF/ })).toBeInTheDocument();
  expect(calls.map((call) => call.command)).not.toContain("marketplace.uninstall");
  await user.keyboard("{Escape}");
  await user.click(within(window).getByRole("button", { name: "Installer Bonjour" }));
  expect(await screen.findByRole("dialog", { name: "Installation de Bonjour" })).toBeVisible();
});

it("Marketplaces : la fenêtre donne le lien à partager", async () => {
  const user = userEvent.setup();
  useModulesPage.setState({ tab: "catalog", catalog: "modules:equipe" });
  showExtensions();
  const window = await screen.findByRole("dialog", { name: /Équipe/ }, { timeout: 5000 });
  await user.click(within(window).getByRole("button", { name: "Copier le lien" }));
  await waitFor(async () => expect(await navigator.clipboard.readText()).toBe("https://git.example/equipe.git"));
});

it("Marketplaces : un marketplace injoignable garde ses modules connus, et un encart local le dit", async () => {
  useModules.setState({
    marketplaces: [{ ...equipe, error: "dépôt injoignable" }] as never,
    failures: { catalog: "Équipe : dépôt injoignable" },
  });
  useModulesPage.setState({ tab: "catalog" });
  const user = userEvent.setup();
  showExtensions();
  await user.click(await screen.findByRole("row", { name: /Équipe/ }));
  const window = await screen.findByRole("dialog", { name: /Équipe/ });
  expect(within(window).getByRole("button", { name: "Installer Bonjour" })).toBeInTheDocument();
  expect(within(window).getByText(/dépôt injoignable/)).toBeVisible();
  expect(within(window).getByRole("button", { name: "Réessayer" })).toBeVisible();
});

it("un marketplace de skills injoignable : Modules affiche quand même ce qui est installé", async () => {
  useModules.setState({ catalog: [] });
  useApm.setState({ marketplaces: undefined, marketplacesFailure: "outils est injoignable" });
  showExtensions();
  expect(within(await installedList()).getByText("Factures PDF")).toBeInTheDocument();
});

it("Skills liste installés et disponibles ; activer un disponible l’installe par APM, puis l’active", async () => {
  useModulesPage.setState({ tab: "skills" });
  show(useSkillsTab);
  await screen.findByRole("grid", { name: /^Skills/ });
  const rows = gridRows(/^Skills/);
  expect(rows).toHaveLength(2);
  expect(rows.find((row) => row.includes("pptx"))).toMatch(/APM · outils/);
  skills = {
    ...skills,
    space: [...skills.space, { ...skills.space[0], name: "pptx", active: false, dir: "/espace/x/pptx" }],
  };
  await userEvent.setup().click(screen.getByRole("switch", { name: "Activer pptx" }));
  await waitFor(() => expect(calls.map((call) => call.command)).toContain("skills.setActive"));
  expect(calls).toContainEqual({ command: "skillsApm.install", args: { source: "docs@outils", skills: ["pptx"] } });
  expect(calls).toContainEqual({ command: "skills.setActive", args: { name: "pptx", active: true } });
});

it("refusé par le scan : rien n’est activé, et le skill reste disponible", async () => {
  installReply = async () => {
    throw Object.assign(new Error("caractères cachés"), { detail: { scan: true } });
  };
  useModulesPage.setState({ tab: "skills" });
  show(useSkillsTab);
  await screen.findByRole("grid", { name: /^Skills/ });
  await userEvent.setup().click(screen.getByRole("switch", { name: "Activer pptx" }));
  await waitFor(() => expect(calls.map((call) => call.command)).toContain("skillsApm.install"));
  await act(async () => undefined);
  expect(calls.map((call) => call.command)).not.toContain("skills.setActive");
  expect(screen.getByRole("switch", { name: "Activer pptx" })).not.toBeChecked();
});

it("la fiche d’un skill disponible ne propose pas de revenir à une version d’avant : il n’est pas installé", async () => {
  useModulesPage.setState({ tab: "skills" });
  show(useSkillsTab);
  await userEvent.setup().click(await screen.findByRole("row", { name: /pptx/ }));
  const window = await screen.findByRole("dialog", { name: /pptx/ });
  expect(within(window).getByRole("button", { name: "Installer et activer" })).toBeVisible();
  expect(within(window).queryByRole("button", { name: "Revenir à la version d’avant" })).toBeNull();
});

/** Choisit une politique dans la liste « Politique » d’une fenêtre. */
async function choosePolicy(user: ReturnType<typeof userEvent.setup>, window: HTMLElement, choice: string) {
  await user.click(within(window).getByRole("button", { name: /Politique/ }));
  await user.click(await screen.findByRole("option", { name: choice }));
}

it("Marketplaces : la politique de mise à jour d’un marketplace se règle dans sa fenêtre", async () => {
  const user = userEvent.setup();
  useModulesPage.setState({ tab: "catalog", catalog: "skills:outils" });
  showExtensions();
  const window = await screen.findByRole("dialog", { name: /outils/ }, { timeout: 5000 });
  await user.click(within(window).getByRole("button", { name: "Mises à jour : Manuelle" }));
  await choosePolicy(user, window, "Automatique");
  expect(calls).toContainEqual({
    command: "updatePolicy.set",
    args: { scope: "marketplace", kind: "skills", id: "outils", policy: "auto" },
  });
  expect(await within(window).findByRole("button", { name: "Mises à jour : Automatique" })).toBeVisible();
});

it("Skills : un skill reprend la politique de son marketplace, ou a la sienne ; une version bloquée se signale", async () => {
  const user = userEvent.setup();
  policies.marketplaces["skills:outils"] = "auto";
  const update = {
    package: "acme/outils",
    skills: ["xlsx"],
    from: "aaaaaaa",
    to: "bbbbbbb",
    functions: [],
    scripts: [],
    modified: [],
  };
  useApm.setState({
    status: {
      installed: true,
      uv: true,
      tokens: {} as never,
      updates: { pending: [], kept: [], held: [update], checkedAt: 1 },
    },
  });
  useModulesPage.setState({ tab: "skills", skills: "space:xlsx" });
  show(useSkillsTab);
  await screen.findByRole("grid", { name: /^Skills/, hidden: true });
  expect(gridRows(/^Skills/).find((row) => row.includes("xlsx"))).toMatch(/Version bloquée/);
  const sheet = await screen.findByRole("dialog", { name: /xlsx/ });
  expect(within(sheet).getByRole("button", { name: /Comme le marketplace \(automatique\)/ })).toBeVisible();
  expect(within(sheet).getByText(/non appliquée \(bloquée\)/)).toBeVisible();
  await choosePolicy(user, sheet, "Bloquée");
  expect(calls).toContainEqual({
    command: "updatePolicy.set",
    args: { scope: "skill", id: "xlsx", policy: "blocked" },
  });
  expect(await within(sheet).findByRole("button", { name: /Bloquée/ })).toBeVisible();
});

it("Skills : la version et la plage suivie ; une nouvelle version majeure demande l’accord, même en Automatique", async () => {
  const user = userEvent.setup();
  policies.skills.xlsx = "auto";
  skills = { ...skills, space: [{ ...skills.space[0], version: "1.1.0", range: "^1.1.0" }] };
  useSkills.setState({ list: skills });
  const major = {
    package: "acme/outils",
    skills: ["xlsx"],
    from: "aaaaaaa",
    to: "ccccccc",
    fromVersion: "1.1.0",
    toVersion: "2.0.0",
    major: true,
    functions: [],
    scripts: [],
    modified: [],
  };
  useApm.setState({
    status: {
      installed: true,
      uv: true,
      tokens: {} as never,
      updates: { pending: [major], kept: [], held: [], checkedAt: 1 },
    },
  });
  useModulesPage.setState({ tab: "skills", skills: "space:xlsx" });
  show(useSkillsTab);
  await screen.findByRole("grid", { name: /^Skills/, hidden: true });
  expect(gridRows(/^Skills/).find((row) => row.includes("xlsx"))).toMatch(/1\.1\.0.*Majeure 2\.0\.0/);
  const sheet = await screen.findByRole("dialog", { name: /xlsx/ });
  expect(await within(sheet).findByText(/\^1\.1\.0 : versions 1\.x/)).toBeVisible();
  expect(
    within(sheet).getByText(/Nouvelle version majeure 2\.0\.0, en attente de votre accord : 1\.1\.0 → 2\.0\.0/),
  ).toBeVisible();
  // L’action se voit en tête de la fenêtre, sans menu.
  await user.click(within(sheet).getByRole("button", { name: "Passer à la version 2.0.0" }));
  await user.click(await screen.findByRole("button", { name: "Passer à cette version" }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: "skillsApm.acceptUpdate", args: { package: "acme/outils", major: true } }),
  );
});

it("Modules : une nouvelle version majeure se signale, avec son bouton « Mettre à jour »", async () => {
  useModules.setState({
    overview: [
      { ...overview("factures", "Factures PDF"), status: { label: "Majeure 2.0.0", tone: "warning" } },
    ] as never,
    updates: [{ module: "factures", available: "2.0.0", blocked: null, major: true }] as never,
  });
  showExtensions();
  const installed = await installedList();
  expect(within(installed).getByText("2.0.0 disponible")).toBeInTheDocument();
  expect(within(installed).getByRole("button", { name: "Mettre à jour" })).toBeInTheDocument();
});

/**
 * Plugins : Marketplaces liste les marketplaces, et leurs modules s’installent depuis leur fiche ; Installés liste les
 * modules venus d’un marketplace, et un clic ouvre leur fiche dans le panneau de détail ; Skills liste les skills et ce que les
 * marketplaces de skills proposent. Un marketplace injoignable laisse les listes afficher ce qui est installé.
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

import { SocleProvider } from "socle-ui";
import { invoke, onNativeEvent } from "../../../lib/native";
import { useShell } from "../../../shell/store";
import { useApm } from "../../skills/apm";
import { type SkillsList, useSkills } from "../../skills/store";
import { type UpdatePolicies, usePolicies } from "../../updates/policy";
import { useModules } from "../store";
import { useCatalogTab } from "./CatalogTab";
import { useInstalledTab } from "./InstalledTab";
import ModulesView from "./ModulesView";
import { closeModule, useModulesDetail, useModulesPage } from "./open";
import { useSkillsTab } from "./SkillsTab";

let calls: Array<{ command: string; args: Record<string, unknown> }>;
let skills: SkillsList;
let installReply: () => Promise<unknown>;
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

/** La page Création comme la coquille la monte : le contenu, et le panneau de détail qu’il remplit. */
function Creation() {
  const detail = useModulesDetail((state) => state.detail);
  const open = useModulesDetail((state) => state.open);
  return (
    <>
      <ModulesView />
      {detail && open ? <aside aria-label="Détail">{detail}</aside> : null}
    </>
  );
}

const showCreation = () =>
  render(
    <SocleProvider>
      <Creation />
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
  useModulesPage.setState({ tab: "installed", opened: null, catalog: null, skills: null });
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
  within(screen.getByRole("grid", { name }))
    .getAllByRole("row")
    .slice(1)
    .map((row) => row.textContent ?? "");

/** Les lignes de la vitrine qui portent ce nom. */
const offers = (name: string) =>
  screen.queryAllByRole("row").filter((row) => within(row).queryByText(name, { exact: true }) !== null);

it("Marketplaces : une vitrine des modules proposés, et les marketplaces branchés au second plan", async () => {
  useModulesPage.setState({ tab: "catalog" });
  show(useCatalogTab);
  // Chaque module proposé a sa ligne, avec un bouton visible selon son état.
  expect(await screen.findByRole("button", { name: "Installer Bonjour" })).toBeVisible();
  expect(screen.getByRole("button", { name: "Ouvrir Factures PDF" })).toBeVisible();
  expect(gridRows(/Modules proposés/)).toEqual([
    expect.stringMatching(/Bonjour.*Salue.*1\.2\.0.*Équipe.*Installer/),
    expect.stringMatching(/Factures PDF.*1\.0\.0.*Équipe.*Installé.*Ouvrir/),
  ]);
  // Les marketplaces, de modules et de skills, dessous ; ni adresse ni type en tête.
  const list = screen.getByRole("grid", { name: "Marketplaces branchés" });
  expect(
    within(list)
      .getAllByRole("row")
      .map((row) => row.textContent),
  ).toEqual([expect.stringMatching(/Équipe.*2 modules/), expect.stringMatching(/outils.*2 skills/)]);
  expect(screen.queryByText("https://git.example/equipe.git")).toBeNull();
  // Rien de choisi : pas de fiche.
  expect(within(screen.getByRole("complementary", { name: "Fiche" })).queryByRole("heading")).toBeNull();
});

it("Marketplaces : la recherche et le marketplace filtrent les cartes", async () => {
  const user = userEvent.setup();
  useModulesPage.setState({ tab: "catalog" });
  show(useCatalogTab);
  await screen.findByRole("button", { name: "Installer Bonjour" });
  await user.type(screen.getByRole("combobox", { name: "Rechercher dans les modules" }), "salue");
  await waitFor(() => expect(offers("Factures PDF")).toHaveLength(0));
  expect(offers("Bonjour")).toHaveLength(1);
  await user.clear(screen.getByRole("combobox", { name: "Rechercher dans les modules" }));
  await user.type(screen.getByRole("combobox", { name: "Rechercher dans les modules" }), "introuvable");
  expect(await screen.findByText("Aucun module ne correspond")).toBeVisible();
});

it("Installés liste les modules venus d’un marketplace ; un clic ouvre leur fiche", async () => {
  const user = userEvent.setup();
  show(useInstalledTab);
  await screen.findByRole("grid", { name: /Installés/ });
  const rows = gridRows(/Installés/);
  expect(rows).toEqual([expect.stringMatching(/Factures PDF.*Équipe.*1\.0\.0.*À jour.*Actif/)]);
  expect(rows.join(" ")).not.toMatch(/Bonjour/);
  await user.click(screen.getByRole("row", { name: /Factures PDF/ }));
  expect(useModulesPage.getState().opened).toBe("factures");
  // La fiche du module va au panneau de la coquille (`ModulesView`), pas dans les fenêtres de l’onglet.
  expect(within(screen.getByRole("complementary", { name: "Fiche" })).queryByRole("heading")).toBeNull();
});

it("un clic sur un module ouvre sa fiche dans le panneau de droite ; la liste reste, aucun onglet ne s’ouvre", async () => {
  const user = userEvent.setup();
  useModulesDetail.setState({ detail: null, open: false });
  showCreation();
  await user.click(await screen.findByRole("row", { name: /Factures PDF/ }));
  const panel = await screen.findByRole("complementary", { name: "Détail" }, { timeout: 5000 });
  expect(await within(panel).findByRole("heading", { name: "Factures PDF" }, { timeout: 5000 })).toBeInTheDocument();
  for (const label of ["Pages", "Fonctions", "Activité", "Skills", "Version"])
    expect(within(panel).getByRole("button", { name: label })).toBeInTheDocument();
  // Les actions du module en tête du panneau.
  expect(within(panel).getByRole("group", { name: "Actions sur Factures PDF" })).toBeInTheDocument();
  // La liste reste à sa place, la ligne choisie ; pas de vue fermable.
  expect(screen.getByRole("grid", { name: /Installés/ })).toBeInTheDocument();
  expect(screen.queryByRole("tab", { name: "Factures PDF" })).toBeNull();
  // Fermer le panneau garde le choix ; un nouveau clic sur le module le rouvre.
  act(() => useModulesDetail.setState({ open: false }));
  expect(screen.queryByRole("complementary", { name: "Détail" })).toBeNull();
  await user.click(screen.getByRole("row", { name: /Factures PDF/ }));
  expect(await screen.findByRole("complementary", { name: "Détail" })).toBeInTheDocument();
  act(() => closeModule());
  await waitFor(() => expect(screen.queryByRole("complementary", { name: "Détail" })).toBeNull());
  expect(screen.getByRole("grid", { name: /Installés/ })).toBeInTheDocument();
});

it("sans choix, aucun onglet de Création ne publie de panneau ; changer d’onglet oublie le choix", async () => {
  useModules.setState({ accounts: { clients: { clients: [], needs: [], redirectUri: null }, vault: [] } as never });
  useModulesDetail.setState({ detail: null, open: false });
  showCreation();
  for (const tab of ["dashboard", "installed", "skills", "accounts", "catalog"] as const) {
    act(() => useModulesPage.setState({ tab }));
    // Laisse l’onglet (chargé à la demande) se monter et publier ce qu’il publie.
    await act(async () => new Promise((resolve) => setTimeout(resolve, 50)));
    expect(useModulesDetail.getState().detail, tab).toBeNull();
    expect(screen.queryByRole("complementary", { name: "Détail" })).toBeNull();
  }
  // Un marketplace choisi ouvre sa fiche ; un autre onglet l’oublie : en revenant, aucun panneau.
  const user = userEvent.setup();
  await user.click(await screen.findByRole("row", { name: /Équipe/ }));
  await waitFor(() => expect(useModulesDetail.getState().detail).not.toBeNull());
  act(() => useModulesPage.setState({ tab: "skills" }));
  expect(useModulesPage.getState().catalog).toBeNull();
  act(() => useModulesPage.setState({ tab: "catalog" }));
  await act(async () => undefined);
  expect(useModulesDetail.getState().detail).toBeNull();
});

it("le panneau d’un module s’affiche tout de suite quand la fiche des modules ne répond jamais", async () => {
  useModules.setState({ overview: undefined, updates: [] });
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  useModulesPage.setState({ tab: "dashboard", opened: "factures" });
  useModulesDetail.setState({ open: true });
  showCreation();
  const panel = await screen.findByRole("complementary", { name: "Détail" }, { timeout: 5000 });
  expect(await within(panel).findByRole("button", { name: "Pages" }, { timeout: 5000 })).toBeInTheDocument();
});

it("Marketplaces : un module disponible s’installe en un clic sur son bouton visible, sans survol", async () => {
  const user = userEvent.setup();
  useModulesPage.setState({ tab: "catalog" });
  show(useCatalogTab);
  const install = await screen.findByRole("button", { name: "Installer Bonjour" });
  // Le bouton se voit sans survol : il n’est ni caché ni dans un menu.
  expect(install).toBeVisible();
  await user.click(install);
  expect(await screen.findByRole("dialog", { name: /Importer Bonjour/ })).toBeVisible();
});

it("Marketplaces : deux modules du même nom (Atlassian) ont chacun leur ligne, distinguée par son identifiant", async () => {
  const user = userEvent.setup();
  useModules.setState({
    catalog: ["atlassian", "atls"].map((id) => ({
      key: `equipe/${id}`,
      marketplace: equipe as never,
      module: { id, name: "Atlassian", version: "1.0.0" },
    })) as never,
  });
  useModulesPage.setState({ tab: "catalog" });
  show(useCatalogTab);
  const buttons = await screen.findAllByRole("button", { name: "Installer Atlassian" });
  expect(buttons).toHaveLength(2);
  expect(gridRows(/Modules proposés/)).toEqual([
    expect.stringMatching(/Atlassian.*atlassian/),
    expect.stringMatching(/Atlassian.*atls/),
  ]);
  await user.click(buttons[1]!);
  expect(await screen.findByRole("dialog", { name: /Importer Atlassian/ })).toBeVisible();
});

it("Marketplaces : un marketplace injoignable garde ses modules connus, et un encart local le dit", async () => {
  useModules.setState({
    marketplaces: [{ ...equipe, error: "dépôt injoignable" }] as never,
    failures: { catalog: "Équipe : dépôt injoignable" },
  });
  useModulesPage.setState({ tab: "catalog" });
  show(useCatalogTab);
  expect(await screen.findByRole("button", { name: "Installer Bonjour" })).toBeVisible();
  expect(screen.getByText(/Un marketplace ne répond pas.*Équipe : dépôt injoignable/)).toBeVisible();
  expect(screen.getByRole("button", { name: "Réessayer" })).toBeVisible();
});

it("Marketplaces : le catalogue ne répond jamais, la page s’affiche quand même", async () => {
  useModules.setState({ catalog: undefined });
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  useModulesPage.setState({ tab: "catalog" });
  show(useCatalogTab);
  expect(await screen.findByRole("combobox", { name: "Rechercher dans les modules" })).toBeVisible();
  expect(screen.getByRole("heading", { name: "Modules proposés" })).toBeVisible();
  expect(screen.getByRole("grid", { name: "Marketplaces branchés" })).toBeVisible();
});

it("Marketplaces : un clic sur un marketplace ouvre sa fiche, actions en tête ; il donne son lien à partager", async () => {
  const user = userEvent.setup();
  useModulesPage.setState({ tab: "catalog" });
  show(useCatalogTab);
  await user.click(await screen.findByRole("row", { name: /Équipe/ }));
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByRole("heading", { name: "Équipe" })).toBeVisible();
  await user.click(within(sheet).getByRole("button", { name: "Copier le lien" }));
  await waitFor(async () => expect(await navigator.clipboard.readText()).toBe("https://git.example/equipe.git"));
  // « Voir ses modules » filtre la vitrine sur ce marketplace.
  await user.click(within(sheet).getByRole("button", { name: "Voir ses modules" }));
  expect(offers("Bonjour")).toHaveLength(1);
});

it("un marketplace injoignable : Modules et Skills affichent quand même ce qui est installé", async () => {
  useModules.setState({ catalog: [] });
  useApm.setState({ marketplaces: undefined, marketplacesFailure: "outils est injoignable" });
  show(useInstalledTab);
  await screen.findByRole("grid", { name: /Installés/ });
  expect(gridRows(/Installés/)).toEqual([expect.stringContaining("Factures PDF")]);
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

/** Choisit une politique dans le menu de la ligne « Mises à jour » d’une fiche. */
async function choosePolicy(user: ReturnType<typeof userEvent.setup>, name: string, choice: string) {
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  await user.click(within(sheet).getByRole("button", { name: `Changer la politique de mise à jour de ${name}` }));
  await user.click(await screen.findByRole("menuitemradio", { name: choice }));
}

it("Marketplaces : la politique de mise à jour d’un marketplace se règle dans sa fiche", async () => {
  const user = userEvent.setup();
  useModulesPage.setState({ tab: "catalog", catalog: "skills:outils" });
  show(useCatalogTab);
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByText("Manuelle, pour ses skills")).toBeVisible();
  await choosePolicy(user, "outils", "Automatique");
  expect(calls).toContainEqual({
    command: "updatePolicy.set",
    args: { scope: "marketplace", kind: "skills", id: "outils", policy: "auto" },
  });
  expect(await within(sheet).findByText("Automatique, pour ses skills")).toBeVisible();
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
  await screen.findByRole("grid", { name: /^Skills/ });
  expect(gridRows(/^Skills/).find((row) => row.includes("xlsx"))).toMatch(/Version bloquée/);
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByText("Comme le marketplace (automatique)")).toBeVisible();
  expect(within(sheet).getByText(/non appliquée \(bloquée\)/)).toBeVisible();
  await choosePolicy(user, "xlsx", "Bloquée");
  expect(calls).toContainEqual({
    command: "updatePolicy.set",
    args: { scope: "skill", id: "xlsx", policy: "blocked" },
  });
  expect(await within(sheet).findByText("Bloquée")).toBeVisible();
});

it("Module installé : en Automatique, une fonction changée attend l’accord ; Bloquée se choisit dans sa page", async () => {
  const user = userEvent.setup();
  useModules.setState({
    updates: [
      {
        module: "factures",
        name: "Factures PDF",
        current: "1.0.0",
        available: "1.1.0",
        pinned: false,
        sourceMissing: false,
        withdrawn: false,
        marketplace: "equipe",
        marketplaceName: "Équipe",
        source: equipe.url,
        notes: "",
        changes: {
          pagesAdded: [],
          pagesRemoved: [],
          functionsAdded: ["compter"],
          functionsRemoved: [],
          newAccesses: [],
        },
        dependencies: [],
        blocked: null,
        locallyModified: false,
        edited: false,
        policy: "auto",
        ownPolicy: null,
        inheritedPolicy: "auto",
        approval: ["fonction compter"],
        rollback: true,
      },
    ] as never,
  });
  const page = await openVersion(user);
  expect(within(page).getByText("v1.1.0 attend votre accord : fonction compter")).toBeVisible();
  await user.click(within(page).getByRole("button", { name: /Politique/ }));
  await user.click(await screen.findByRole("menuitemradio", { name: "Bloquée" }));
  expect(calls).toContainEqual({
    command: "updatePolicy.set",
    args: { scope: "module", id: "factures", policy: "blocked" },
  });
  expect(await within(page).findByText("v1.1.0 existe, non appliquée (bloquée)")).toBeVisible();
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
  await screen.findByRole("grid", { name: /^Skills/ });
  expect(gridRows(/^Skills/).find((row) => row.includes("xlsx"))).toMatch(/1\.1\.0.*Majeure 2\.0\.0/);
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByText(/\^1\.1\.0 : versions 1\.x/)).toBeVisible();
  expect(
    within(sheet).getByText(/Nouvelle version majeure 2\.0\.0, en attente de votre accord : 1\.1\.0 → 2\.0\.0/),
  ).toBeVisible();
  await user.click(within(sheet).getByRole("button", { name: "Plus d'actions" }));
  await user.click(await screen.findByRole("menuitem", { name: "Passer à la version 2.0.0" }));
  await user.click(await screen.findByRole("button", { name: "Passer à cette version" }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: "skillsApm.acceptUpdate", args: { package: "acme/outils", major: true } }),
  );
});

/** Ouvre le panneau de Factures PDF, rubrique Version dépliée. */
async function openVersion(user: ReturnType<typeof userEvent.setup>) {
  useModulesPage.setState({ tab: "installed", opened: "factures" });
  useModulesDetail.setState({ open: true });
  showCreation();
  const panel = await screen.findByRole("complementary", { name: "Détail" }, { timeout: 5000 });
  // La rubrique Version est repliée à l’ouverture.
  await user.click(await within(panel).findByRole("button", { name: "Version" }, { timeout: 5000 }));
  return within(panel).getByRole("region", { name: "Version" });
}

it("Installés : une nouvelle version majeure se signale dans la liste et attend l’accord", async () => {
  useModules.setState({
    overview: [
      { ...overview("factures", "Factures PDF"), status: { label: "Majeure 2.0.0", tone: "warning" } },
    ] as never,
    updates: [
      {
        module: "factures",
        name: "Factures PDF",
        current: "1.4.0",
        available: "2.0.0",
        pinned: false,
        sourceMissing: false,
        withdrawn: false,
        marketplace: "equipe",
        marketplaceName: "Équipe",
        source: equipe.url,
        notes: "",
        changes: { pagesAdded: [], pagesRemoved: [], functionsAdded: [], functionsRemoved: [], newAccesses: [] },
        dependencies: [],
        blocked: null,
        locallyModified: false,
        edited: false,
        policy: "auto",
        ownPolicy: null,
        inheritedPolicy: "auto",
        approval: ["nouvelle version majeure 2.0.0"],
        major: true,
        rollback: false,
      },
    ] as never,
  });
  const user = userEvent.setup();
  const view = show(useInstalledTab);
  await screen.findByRole("grid", { name: /Installés/ });
  expect(gridRows(/Installés/).find((row) => row.includes("Factures PDF"))).toMatch(
    /v2\.0\.0 disponible.*Majeure 2\.0\.0/,
  );
  view.unmount();
  const page = await openVersion(user);
  expect(within(page).getByText("v2.0.0, nouvelle version majeure : attend votre accord")).toBeVisible();
  expect(within(page).getByText(/Versions 1\.x ; une nouvelle version majeure demande votre accord/)).toBeVisible();
});

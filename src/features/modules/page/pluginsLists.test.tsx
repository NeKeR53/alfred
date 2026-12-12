/**
 * Plugins : Marketplaces liste les marketplaces seulement ; Modules et Skills listent aussi ce que les marketplaces
 * proposent, une ligne par élément. Un marketplace injoignable laisse les listes afficher ce qui est installé.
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
import { useModulesPage } from "./open";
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
    snapshot: { path: "/espace", modules: [], sections: [], functions: [], pages: [] } as never,
    view: { kind: "modules" },
  });
  useModulesPage.setState({ tab: "installed", installed: null, catalog: null, skills: null });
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

it("Marketplaces liste les marketplaces seulement, de modules et de skills", async () => {
  useModulesPage.setState({ tab: "catalog" });
  show(useCatalogTab);
  await screen.findByRole("grid", { name: /Marketplaces/ });
  const rows = gridRows(/Marketplaces/);
  expect(rows).toHaveLength(2);
  expect(rows[0]).toMatch(/Équipe.*Modules.*git\.example.*2/);
  expect(rows[1]).toMatch(/outils.*Skills.*acme\/outils.*2/);
  expect(rows.join(" ")).not.toMatch(/Bonjour|pptx/);
});

it("Modules liste les installés et les disponibles ; un disponible s’installe par le parcours d’import", async () => {
  const user = userEvent.setup();
  show(useInstalledTab);
  await screen.findByRole("grid", { name: /Modules/ });
  const rows = gridRows(/Modules/);
  expect(rows).toHaveLength(2);
  expect(rows.find((row) => row.includes("Factures PDF"))).toMatch(/Actif/);
  expect(rows.find((row) => row.includes("Bonjour"))).toMatch(/Marketplace Équipe.*Disponible/);
  await user.click(screen.getByRole("row", { name: /Bonjour/ }));
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByText("Livre le skill bonjour")).toBeVisible();
  await user.click(within(sheet).getByRole("button", { name: "Installer" }));
  expect(await screen.findByRole("dialog", { name: /Importer Bonjour/ })).toBeVisible();
  expect(screen.getByText(/Livre le skill bonjour\. Il rejoint les skills/)).toBeVisible();
});

it("un marketplace injoignable : Modules et Skills affichent quand même ce qui est installé", async () => {
  useModules.setState({ catalog: [] });
  useApm.setState({ marketplaces: undefined, marketplacesFailure: "outils est injoignable" });
  show(useInstalledTab);
  await screen.findByRole("grid", { name: /Modules/ });
  expect(gridRows(/Modules/)).toEqual([expect.stringContaining("Factures PDF")]);
});

it("Skills liste installés et disponibles ; activer un disponible l’installe par APM, puis l’active", async () => {
  useModulesPage.setState({ tab: "skills" });
  show(useSkillsTab);
  await screen.findByRole("grid", { name: /Skills/ });
  const rows = gridRows(/Skills/);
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
  await screen.findByRole("grid", { name: /Skills/ });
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
  await screen.findByRole("grid", { name: /Skills/ });
  expect(gridRows(/Skills/).find((row) => row.includes("xlsx"))).toMatch(/Version bloquée/);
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

it("Modules : en Automatique, une fonction changée attend l’accord ; Bloquée se choisit dans la fiche", async () => {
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
  useModulesPage.setState({ tab: "installed", installed: "factures" });
  show(useInstalledTab);
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByText("Comme le marketplace (automatique)")).toBeVisible();
  expect(within(sheet).getByText("v1.1.0 attend votre accord : fonction compter")).toBeVisible();
  await choosePolicy(user, "Factures PDF", "Bloquée");
  expect(calls).toContainEqual({
    command: "updatePolicy.set",
    args: { scope: "module", id: "factures", policy: "blocked" },
  });
  expect(await within(sheet).findByText("v1.1.0 existe, non appliquée (bloquée)")).toBeVisible();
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
  await screen.findByRole("grid", { name: /Skills/ });
  expect(gridRows(/Skills/).find((row) => row.includes("xlsx"))).toMatch(/1\.1\.0.*Majeure 2\.0\.0/);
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

it("Modules : une nouvelle version majeure se signale dans la liste et attend l’accord", async () => {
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
  useModulesPage.setState({ tab: "installed", installed: "factures" });
  show(useInstalledTab);
  await screen.findByRole("grid", { name: /Modules/ });
  expect(gridRows(/Modules/).find((row) => row.includes("Factures PDF"))).toMatch(/Majeure 2\.0\.0/);
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByText("v2.0.0, nouvelle version majeure : attend votre accord")).toBeVisible();
  expect(within(sheet).getByText(/Versions 1\.x ; une nouvelle version majeure demande votre accord/)).toBeVisible();
});

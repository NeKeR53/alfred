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
import { useModules } from "../store";
import { useCatalogTab } from "./CatalogTab";
import { useInstalledTab } from "./InstalledTab";
import { useModulesPage } from "./open";
import { useSkillsTab } from "./SkillsTab";

let calls: Array<{ command: string; args: Record<string, unknown> }>;
let skills: SkillsList;
let installReply: () => Promise<unknown>;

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
  useShell.setState({ snapshot: { path: "/espace", modules: [] } as never, view: { kind: "modules" } });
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

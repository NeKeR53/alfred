import { screen, within } from "@testing-library/react";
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

import { render } from "@testing-library/react";
import { SocleProvider } from "socle-ui";
import { invoke, onNativeEvent } from "../../../lib/native";
import { useShell } from "../../../shell/store";
import { useApm } from "../../skills/apm";
import { useSkills } from "../../skills/store";
import { useModules } from "../store";
import { useCatalogTab } from "./CatalogTab";
import { useModulesPage } from "./open";

let calls: Array<{ command: string; args: Record<string, unknown> }>;

function Tab() {
  const { main, detail } = useCatalogTab();
  return (
    <>
      {main}
      <aside aria-label="Fiche">{detail}</aside>
    </>
  );
}

const renderTab = () =>
  render(
    <SocleProvider>
      <Tab />
    </SocleProvider>,
  );

const equipe = { id: "equipe", name: "Équipe", url: "https://git.example/equipe.git" };

beforeEach(() => {
  calls = [];
  useShell.setState({ snapshot: { path: "/espace" } as never });
  useModulesPage.setState({ tab: "catalog", catalog: null });
  useModules.setState({
    marketplaces: [equipe] as never,
    catalog: [
      {
        key: "equipe/bonjour",
        marketplace: equipe as never,
        module: { id: "bonjour", name: "Bonjour", version: "1.0.0", description: "Salue", skill: "bonjour" },
      },
    ],
  });
  useApm.setState({
    status: {
      installed: true,
      uv: true,
      tokens: {} as never,
      updates: { pending: [], kept: [], checkedAt: null },
    },
    marketplaces: [
      {
        name: "outils",
        url: "https://github.com/acme/outils",
        plugins: [
          { name: "docs", description: "Documents de bureau", skills: ["pptx", "xlsx"], install: "docs@outils" },
        ],
      },
    ],
  });
  useSkills.setState({
    list: {
      space: [
        {
          name: "xlsx",
          dir: "/espace/.alfred/apm/.agents/skills/xlsx",
          path: "/espace/.alfred/apm/.agents/skills/xlsx/SKILL.md",
          active: false,
          inSpace: false,
          source: "APM",
        },
      ],
      local: [],
    },
  });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    if (command === "skillsApm.install") return { skills: ["pptx"], hidden: [] };
    if (command === "skills.list") return useSkills.getState().list;
    if (command === "skillsApm.status") return useApm.getState().status;
    if (command === "skillsApm.marketplaces") return { installed: true, marketplaces: useApm.getState().marketplaces };
    if (command === "marketplace.list") return [equipe];
    if (command === "marketplace.modules") return useModules.getState().catalog?.map((entry) => entry.module);
    return null;
  });
});

it("liste modules et skills des marketplaces, une ligne chacun, avec leur type", async () => {
  renderTab();
  const grid = await screen.findByRole("grid", { name: /Marketplaces/ });
  const rows = within(grid).getAllByRole("row").slice(1);
  const texts = rows.map((row) => row.textContent ?? "");
  expect(texts).toHaveLength(3);
  expect(texts.find((text) => text.includes("Bonjour"))).toMatch(/Module.*Équipe/);
  expect(texts.find((text) => text.includes("pptx"))).toMatch(/Skill.*outils/);
  expect(texts.find((text) => text.includes("xlsx"))).toMatch(/Skill.*outils.*Installé/);
});

it("la fiche d’un module dit le skill qu’il livre", async () => {
  const user = userEvent.setup();
  renderTab();
  await user.click(await screen.findByRole("row", { name: /Bonjour/ }));
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByText("Livre le skill bonjour")).toBeVisible();
});

it("la fiche d’un skill l’installe par APM ; un skill déjà là ne s’installe pas deux fois", async () => {
  const user = userEvent.setup();
  renderTab();
  await user.click(await screen.findByRole("row", { name: /pptx/ }));
  const sheet = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(sheet).findByText("Marketplace de skills outils · paquet docs")).toBeVisible();
  await user.click(within(sheet).getByRole("button", { name: "Installer" }));
  expect(calls).toContainEqual({ command: "skillsApm.install", args: { source: "docs@outils", skills: ["pptx"] } });

  const grid = screen.getByRole("grid", { name: /Marketplaces/ });
  await user.click(within(grid).getByRole("row", { name: /xlsx/ }));
  expect(await within(sheet).findByText("Marketplace de skills outils · paquet docs")).toBeVisible();
  expect(within(sheet).getByRole("button", { name: "Installer" })).toHaveAttribute("aria-disabled", "true");
});

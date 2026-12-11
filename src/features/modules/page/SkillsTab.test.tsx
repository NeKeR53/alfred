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

import { render } from "@testing-library/react";
import { SocleProvider } from "socle-ui";
import { invoke, onNativeEvent } from "../../../lib/native";
import { useShell } from "../../../shell/store";
import { type SkillsList, useSkills } from "../../skills/store";
import { useModulesPage } from "./open";
import { skillBody, useSkillsTab } from "./SkillsTab";

let list: SkillsList | "hang";
let calls: Array<{ command: string; args: Record<string, unknown> }>;

function Tab() {
  const { main, detail } = useSkillsTab();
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

beforeEach(() => {
  calls = [];
  list = {
    space: [
      {
        name: "pptx-maison",
        description: "Crée des présentations au format maison",
        dir: "/espace/skills/pptx-maison",
        path: "/espace/skills/pptx-maison/SKILL.md",
        active: true,
        inSpace: false,
      },
    ],
    local: [
      {
        name: "relire",
        description: "Relit un texte",
        dir: "/Users/lea/.claude/skills/relire",
        path: "/Users/lea/.claude/skills/relire/SKILL.md",
        active: false,
        origin: "Claude Code",
        folder: "~/.claude/skills",
        inSpace: false,
      },
    ],
  };
  useShell.setState({ snapshot: { path: "/espace" } as never });
  useSkills.setState({ list: undefined, failure: undefined, updatedAt: undefined });
  useModulesPage.setState({ tab: "skills", skills: null });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    if (command === "skills.list") return list === "hang" ? new Promise(() => {}) : list;
    if (command === "skills.read")
      return {
        body: "---\nname: pptx-maison\n---\n# Utilisation\nLancer scripts/build.py",
        truncated: false,
        files: [{ path: "scripts/build.py", size: 2048 }],
        complete: true,
      };
    if (command === "skills.setActive") return null;
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("liste les skills de l’espace et du poste, une ligne chacun, et ouvre la fiche avec le SKILL.md", async () => {
  const user = userEvent.setup();
  renderTab();
  const grid = await screen.findByRole("grid", { name: /Skills/ });
  const space = within(grid).getByRole("row", { name: /pptx-maison/ });
  expect(space).toHaveTextContent("Espace de travail");
  expect(space).toHaveTextContent("Actif");
  expect(within(grid).getByRole("row", { name: /relire/ })).toHaveTextContent("Claude Code · ~/.claude/skills");
  await user.click(space);
  const card = screen.getByRole("complementary", { name: "Fiche" });
  expect(await within(card).findByRole("heading", { name: "Utilisation" })).toBeInTheDocument();
  expect(within(card).queryByText(/name: pptx-maison/)).toBeNull();
  expect(calls.find((call) => call.command === "skills.read")?.args).toEqual({ dir: "/espace/skills/pptx-maison" });
  await user.click(within(card).getByRole("button", { name: "Désactiver" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "skills.setActive")?.args).toEqual({
      name: "pptx-maison",
      active: false,
    }),
  );
  expect(useSkills.getState().list?.space[0]?.active).toBe(false);
});

it("s’affiche tout de suite quand la lecture des skills ne répond jamais", async () => {
  list = "hang";
  renderTab();
  // Le titre, la description et l’action d’import sont là ; la liste attend en squelettes.
  expect(await screen.findByRole("heading", { name: "Skills" })).toBeInTheDocument();
  expect(screen.queryByRole("row", { name: /pptx-maison/ })).toBeNull();
});

it("retire l’en-tête YAML du SKILL.md affiché", () => {
  expect(skillBody("---\nname: x\ndescription: y\n---\n# Titre\nCorps")).toBe("# Titre\nCorps");
  expect(skillBody("# Sans en-tête")).toBe("# Sans en-tête");
});

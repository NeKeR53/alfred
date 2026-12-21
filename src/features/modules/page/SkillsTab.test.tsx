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

import { act, render } from "@testing-library/react";
import { SocleProvider } from "socle-ui";
import { invoke, onNativeEvent, pickFolder } from "../../../lib/native";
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
    if (command === "skills.setActive" || command === "skills.setLocalActive") return null;
    if (command === "skills.import") return { name: String(args.path).split("/").at(-1) };
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("liste les skills de l’espace et du poste, une ligne chacun, et ouvre la fiche avec le SKILL.md", async () => {
  const user = userEvent.setup();
  renderTab();
  const grid = await screen.findByRole("grid", { name: /^Skills/ });
  const space = within(grid).getByRole("row", { name: /pptx-maison/ });
  expect(space).toHaveTextContent("Espace de travail");
  expect(within(space).getByRole("switch", { name: "Activer pptx-maison" })).toBeChecked();
  const local = within(grid).getByRole("row", { name: /relire/ });
  expect(local).toHaveTextContent("Claude Code · ~/.claude/skills");
  // Un skill du poste (global) s’active pour l’espace sans import, par son dossier.
  const localSwitch = within(local).getByRole("switch", { name: "Activer relire" });
  expect(localSwitch).toBeEnabled();
  await user.click(localSwitch);
  await waitFor(() =>
    expect(calls.find((call) => call.command === "skills.setLocalActive")?.args).toEqual({
      dir: "/Users/lea/.claude/skills/relire",
      active: true,
    }),
  );
  await user.click(space);
  // La fiche s’ouvre en fenêtre, nommée par le skill.
  const card = await screen.findByRole("dialog", { name: "pptx-maison" });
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

it("bascule un skill par l’interrupteur de sa ligne, sans ouvrir la fiche, et revient si le cœur refuse", async () => {
  const user = userEvent.setup();
  renderTab();
  const grid = await screen.findByRole("grid", { name: /^Skills/ });
  const toggle = within(grid).getByRole("switch", { name: "Activer pptx-maison" });
  let refuse!: (error: Error) => void;
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    if (command === "skills.setActive") return new Promise((_, reject) => (refuse = reject));
    return null;
  });
  await user.click(toggle);
  // Effet immédiat, en cours, et la ligne n’est pas choisie.
  expect(toggle).not.toBeChecked();
  expect(useModulesPage.getState().skills).toBeNull();
  expect(calls.find((call) => call.command === "skills.setActive")?.args).toEqual({
    name: "pptx-maison",
    active: false,
  });
  refuse(new Error("alfred.json en lecture seule"));
  await waitFor(() => expect(toggle).toBeChecked());
  expect(useSkills.getState().list?.space[0]?.active).toBe(true);
});

it("crée un module pour un skill depuis sa fiche, puis ouvre la fiche du module", async () => {
  const user = userEvent.setup();
  useShell.setState({ profile: "creator" });
  useModulesPage.setState({ tab: "skills", skills: "space:pptx-maison" });
  renderTab();
  const card = await screen.findByRole("dialog", { name: "pptx-maison" });
  expect(await within(card).findByRole("button", { name: "Créer un module pour ce skill" })).toBeInTheDocument();
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    if (command === "skills.createModule") return { module: "pptx-maison" };
    if (command === "skills.read") return { body: "", truncated: false, files: [], complete: true };
    return null;
  });
  await user.click(within(card).getByRole("button", { name: "Créer un module pour ce skill" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "skills.createModule")?.args).toEqual({ name: "pptx-maison" }),
  );
  // Le module créé est fait ici : il s’ouvre sur la page Création.
  await waitFor(() => expect(useModulesPage.getState()).toMatchObject({ opened: "pptx-maison" }));
});

it("propose d’ouvrir le module d’un skill qui en a déjà un, et refuse de retirer ce skill", async () => {
  const user = userEvent.setup();
  if (list !== "hang") list.space[0]!.modules = ["presentations"];
  useModulesPage.setState({ tab: "skills", skills: "space:pptx-maison" });
  renderTab();
  const card = await screen.findByRole("dialog", { name: "pptx-maison" });
  expect(await within(card).findByText(/Livré par presentations/)).toBeInTheDocument();
  expect(within(card).getByRole("button", { name: "Ouvrir le module" })).toBeInTheDocument();
  await user.click(within(card).getByRole("button", { name: "Plus d'actions" }));
  expect(await screen.findByRole("menuitem", { name: /Retirer de l’espace/ })).toHaveAttribute("aria-disabled", "true");
});

it("importe un skill du poste depuis sa fiche, et un dossier choisi depuis la page", async () => {
  const user = userEvent.setup();
  vi.mocked(pickFolder).mockResolvedValue("/Users/lea/skills/traduire");
  useModulesPage.setState({ tab: "skills", skills: "local:/Users/lea/.claude/skills/relire" });
  renderTab();
  const card = await screen.findByRole("dialog", { name: "relire" });
  await user.click(await within(card).findByRole("button", { name: "Importer" }));
  const imports = () => calls.filter((call) => call.command === "skills.import").map((call) => call.args);
  await waitFor(() => expect(imports()).toEqual([{ path: "/Users/lea/.claude/skills/relire" }]));

  act(() => useModulesPage.setState({ skills: null }));
  // La même action est visible sur la ligne du skill ; un skill de l’espace n’en a pas.
  const grid = await screen.findByRole("grid", { name: /^Skills/ });
  await user.click(
    within(within(grid).getByRole("row", { name: /relire/ })).getByRole("button", { name: "Importer relire" }),
  );
  await waitFor(() => expect(imports()).toHaveLength(2));
  expect(within(within(grid).getByRole("row", { name: /pptx-maison/ })).queryByRole("button")).toBeNull();
  await user.click(await screen.findByRole("button", { name: "Importer un skill…" }));
  await waitFor(() => expect(imports()).toContainEqual({ path: "/Users/lea/skills/traduire" }));
});

it("ne propose pas d’importer un skill du poste déjà dans l’espace", async () => {
  if (list !== "hang") list.local[0]!.inSpace = true;
  useModulesPage.setState({ tab: "skills", skills: "local:/Users/lea/.claude/skills/relire" });
  renderTab();
  const card = await screen.findByRole("dialog", { name: "relire" });
  expect(await within(card).findByRole("button", { name: /Copier/ })).toBeInTheDocument();
  expect(within(card).queryByRole("button", { name: "Importer" })).toBeNull();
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

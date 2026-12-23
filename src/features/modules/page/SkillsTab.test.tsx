/**
 * Réglages › Skills : ceux de l’espace, ceux de l’ordinateur, ceux que proposent les sources, et la fenêtre d’un skill.
 */
import { act, screen, waitFor, within } from "@testing-library/react";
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

import { invoke, onNativeEvent, pickFolder } from "../../../lib/native";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";
import { useApm } from "../../skills/apm";
import { type SkillsList, useSkills } from "../../skills/store";
import { pressRowAction, renderSections } from "../../space/sections.test-helper";
import { type UpdatePolicies, usePolicies } from "../../updates/policy";
import { useModulesPage } from "./open";
import { skillBody, useComputerSkillsView, useOfferedSkillsView, useSpaceSkillsView } from "./SkillsTab";

let list: SkillsList;
let calls: Array<{ command: string; args: Record<string, unknown> }>;
let policies: UpdatePolicies;
let replies: Record<string, (args: Record<string, unknown>) => unknown>;

const outils = {
  name: "outils",
  url: "https://github.com/acme/outils",
  plugins: [{ name: "docs", description: "Documents de bureau", skills: ["pptx", "xlsx"], install: "docs@outils" }],
};
const apm = (updates = {}) => ({
  installed: true,
  uv: true,
  tokens: {} as never,
  updates: { pending: [], kept: [], held: [], checkedAt: null, ...updates },
});
const update = (more = {}) => ({
  package: "acme/outils",
  skills: ["xlsx"],
  from: "aaaaaaa",
  to: "bbbbbbb",
  functions: [],
  scripts: [],
  modified: [],
  ...more,
});

beforeEach(() => {
  calls = [];
  policies = { marketplaces: {}, modules: {}, skills: {} };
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
  replies = {
    "skills.list": () => list,
    "skills.read": () => ({
      body: "---\nname: pptx-maison\n---\n# Utilisation\nLancer scripts/build.py",
      truncated: false,
      files: [{ path: "scripts/build.py", size: 2048 }],
      complete: true,
    }),
    "skills.import": ({ path }) => ({ name: String(path).split("/").at(-1) }),
    "skillsApm.install": () => ({ skills: ["pptx"], hidden: [] }),
    "skillsApm.status": () => useApm.getState().status,
    "skillsApm.marketplaces": () => ({ installed: true, marketplaces: useApm.getState().marketplaces }),
    "updatePolicy.get": () => policies,
    "updatePolicy.set": ({ scope, kind, id, policy }) => {
      const map = scope === "marketplace" ? policies.marketplaces : policies.skills;
      const key = scope === "marketplace" ? `${kind}:${id}` : String(id);
      if (policy) map[key] = policy as never;
      else delete map[key];
      return structuredClone(policies);
    },
  };
  useShell.setState({ snapshot: { path: "/espace", modules: [], sections: [] } as never });
  useSkills.setState({ list: undefined, failure: undefined, updatedAt: undefined });
  useApm.setState({ status: apm(), marketplaces: [outils], marketplacesFailure: undefined });
  usePolicies.setState({ policies: undefined, failure: undefined });
  useModulesPage.setState({ tab: "skills", skills: null });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    return replies[command]?.(args) ?? null;
  });
});

const args = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);
const space = () => renderSections(useSpaceSkillsView, "Skills");
const computer = () => renderSections(useComputerSkillsView, "Skills");
const offered = () => renderSections(useOfferedSkillsView, "Skills");
const row = (name: string) => screen.getByText(name).closest("[data-setting]") as HTMLElement;

it("Dans cet espace : un skill par ligne, d’où il vient ; « Ouvrir » montre son SKILL.md", async () => {
  const user = userEvent.setup();
  space();
  expect(await screen.findByText("pptx-maison")).toBeInTheDocument();
  expect(row("pptx-maison")).toHaveTextContent("Le vôtre");
  expect(row("xlsx")).toHaveTextContent("outils");
  await user.click(within(row("pptx-maison")).getByRole("button", { name: "Ouvrir" }));
  const window = await screen.findByRole("dialog", { name: "pptx-maison" });
  expect(await within(window).findByRole("heading", { name: "Utilisation" })).toBeInTheDocument();
  expect(within(window).queryByText(/name: pptx-maison/)).toBeNull();
  expect(args("skills.read")).toEqual([{ dir: "/espace/skills/pptx-maison" }]);
  await user.click(within(window).getByRole("button", { name: "Désactiver" }));
  await waitFor(() => expect(args("skills.setActive")).toEqual([{ name: "pptx-maison", active: false }]));
  expect(useSkills.getState().list?.space[0]?.active).toBe(false);
});

it("l’interrupteur d’une ligne agit tout de suite, et revient si le cœur refuse", async () => {
  const user = userEvent.setup();
  let refuse!: (error: Error) => void;
  replies["skills.setActive"] = () => new Promise((_, reject) => (refuse = reject));
  space();
  const toggle = await screen.findByRole("switch", { name: "pptx-maison" });
  await user.click(toggle);
  expect(toggle).not.toBeChecked();
  expect(useModulesPage.getState().skills).toBeNull();
  refuse(new Error("alfred.json en lecture seule"));
  await waitFor(() => expect(toggle).toBeChecked());
  expect(useSkills.getState().list?.space[0]?.active).toBe(true);
});

it("un skill retiré demande une confirmation ; livré par un module, il ne se retire pas", async () => {
  const user = userEvent.setup();
  const [mine] = list.space;
  if (mine) list.space.push({ ...mine, name: "livré", dir: "/m/livré", modules: ["presentations"] });
  space();
  await screen.findByText("pptx-maison");
  await user.click(within(row("pptx-maison")).getByRole("button", { name: "Retirer" }));
  expect(await screen.findByRole("alertdialog")).toHaveTextContent("pptx-maison");
  expect(args("skills.remove")).toEqual([]);
  await user.keyboard("{Escape}");
  expect(within(row("livré")).getByRole("button", { name: "Retirer" })).toHaveAttribute("aria-disabled", "true");
});

it("crée un module pour un skill depuis sa fenêtre, puis l’ouvre sur la page Création", async () => {
  const user = userEvent.setup();
  replies["skills.createModule"] = () => ({ module: "pptx-maison" });
  useShell.setState({ profile: "creator" });
  useModulesPage.setState({ skills: "space:pptx-maison" });
  space();
  const window = await screen.findByRole("dialog", { name: "pptx-maison" });
  await user.click(within(window).getByRole("button", { name: "Créer un module pour ce skill" }));
  await waitFor(() => expect(args("skills.createModule")).toEqual([{ name: "pptx-maison" }]));
  await waitFor(() => expect(useModulesPage.getState()).toMatchObject({ opened: "pptx-maison" }));
});

it("un skill suit la mise à jour de sa source, ou la sienne ; une version bloquée se dit", async () => {
  const user = userEvent.setup();
  policies.marketplaces["skills:outils"] = "auto";
  useApm.setState({ status: apm({ held: [update()], checkedAt: 1 }) });
  useModulesPage.setState({ skills: "space:xlsx" });
  space();
  const window = await screen.findByRole("dialog", { name: "xlsx" });
  expect(await within(window).findByText(/non appliquée \(bloquée\)/)).toBeVisible();
  await user.click(await within(window).findByRole("button", { name: /\(automatique\)/i }));
  await user.click(await screen.findByRole("option", { name: "Bloquée" }));
  expect(args("updatePolicy.set")).toEqual([{ scope: "skill", id: "xlsx", policy: "blocked" }]);
});

it("une nouvelle version majeure se fait depuis la ligne, avec son accord", async () => {
  const user = userEvent.setup();
  const major = update({ fromVersion: "1.1.0", toVersion: "2.0.0", major: true });
  useApm.setState({ status: apm({ pending: [major], checkedAt: 1 }) });
  space();
  await screen.findByText("xlsx");
  await pressRowAction(user, "xlsx", "Passer à la version 2.0.0");
  await user.click(await screen.findByRole("button", { name: "Passer à cette version" }));
  await waitFor(() => expect(args("skillsApm.acceptUpdate")).toEqual([{ package: "acme/outils", major: true }]));
});

it("aucun skill mène à Découvrir ; une liste illisible ne passe pas pour « aucun »", async () => {
  const user = userEvent.setup();
  list = { space: [], local: [] };
  const { unmount } = space();
  await user.click(await screen.findByRole("button", { name: "En choisir un" }));
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("skills:decouvrir");
  unmount();
  act(() => useSkills.setState({ list: undefined }));
  replies["skills.list"] = () => {
    throw new Error("dossier illisible");
  };
  space();
  expect(await screen.findByText("dossier illisible")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "En choisir un" })).toBeNull();
});

it("Sur l’ordinateur : un skill s’utilise là où il est, se copie ici, ou s’importe d’un dossier", async () => {
  const user = userEvent.setup();
  vi.mocked(pickFolder).mockResolvedValue("/Users/lea/skills/traduire");
  computer();
  expect(await screen.findByText("relire")).toBeInTheDocument();
  expect(row("relire")).toHaveTextContent("Claude Code");
  await user.click(screen.getByRole("switch", { name: "relire" }));
  await waitFor(() =>
    expect(args("skills.setLocalActive")).toEqual([{ dir: "/Users/lea/.claude/skills/relire", active: true }]),
  );
  await user.click(within(row("relire")).getByRole("button", { name: "Copier ici" }));
  await waitFor(() => expect(args("skills.import")).toEqual([{ path: "/Users/lea/.claude/skills/relire" }]));
  await user.click(screen.getByRole("button", { name: "Importer un skill" }));
  await waitFor(() => expect(args("skills.import")).toContainEqual({ path: "/Users/lea/skills/traduire" }));
});

it("Sur l’ordinateur : déjà dans l’espace, un skill ne se copie plus", async () => {
  const [local] = list.local;
  if (local) local.inSpace = true;
  computer();
  expect(await screen.findByText("Déjà dans l’espace")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Copier ici" })).toBeNull();
  expect(screen.queryByRole("switch")).toBeNull();
});

it("Découvrir : ce que l’espace n’a pas ; « Ajouter » l’installe par APM, puis l’active", async () => {
  const user = userEvent.setup();
  offered();
  expect(await screen.findByText("pptx")).toBeInTheDocument();
  expect(screen.queryByText("xlsx")).toBeNull();
  const [first] = list.space;
  if (first) list = { ...list, space: [...list.space, { ...first, name: "pptx", active: false, dir: "/espace/pptx" }] };
  await user.click(within(row("pptx")).getByRole("button", { name: "Ajouter" }));
  await waitFor(() => expect(args("skills.setActive")).toEqual([{ name: "pptx", active: true }]));
  expect(args("skillsApm.install")).toEqual([{ source: "docs@outils", skills: ["pptx"] }]);
});

it("Découvrir : refusé par le scan, rien n’est activé et le skill reste proposé", async () => {
  const user = userEvent.setup();
  replies["skillsApm.install"] = () => {
    throw Object.assign(new Error("caractères cachés"), { detail: { scan: true } });
  };
  offered();
  await screen.findByText("pptx");
  await user.click(within(row("pptx")).getByRole("button", { name: "Ajouter" }));
  await waitFor(() => expect(args("skillsApm.install")).toHaveLength(1));
  await act(async () => undefined);
  expect(args("skills.setActive")).toEqual([]);
  expect(screen.getByText("pptx")).toBeInTheDocument();
});

it("Découvrir : une source muette le dit chez elle ; la façon de mettre à jour se règle par source", async () => {
  const user = userEvent.setup();
  useApm.setState({ marketplaces: [outils, { name: "équipe", plugins: [], error: "délai dépassé" }] as never });
  offered();
  expect(await screen.findByText("délai dépassé")).toBeInTheDocument();
  expect(screen.getByText("pptx")).toBeInTheDocument();
  await user.click(screen.getAllByRole("button", { name: /Ses skills attendent votre clic/ })[0] as HTMLElement);
  await user.click(await screen.findByRole("menuitemradio", { name: "Ses skills se mettent à jour seuls" }));
  expect(args("updatePolicy.set")).toEqual([{ scope: "marketplace", kind: "skills", id: "outils", policy: "auto" }]);
});

it("le cœur ne répond jamais : chaque onglet s’affiche, sans prendre l’attente pour « aucun »", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  useApm.setState({ status: undefined, marketplaces: undefined });
  for (const show of [space, computer, offered]) {
    const { unmount } = show();
    expect(screen.getByRole("heading", { name: "Skills" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "En choisir un" })).toBeNull();
    expect(screen.queryByText("Aucun skill sur cet ordinateur")).toBeNull();
    unmount();
  }
});

it("retire l’en-tête YAML du SKILL.md affiché", () => {
  expect(skillBody("---\nname: x\ndescription: y\n---\n# Titre\nCorps")).toBe("# Titre\nCorps");
  expect(skillBody("# Sans en-tête")).toBe("# Sans en-tête");
});

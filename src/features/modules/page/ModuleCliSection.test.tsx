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

import { invoke, onNativeEvent } from "../../../lib/native";
import type { Snapshot } from "../../../lib/types";
import { useShell } from "../../../shell/store";
import { pressRowAction } from "../../space/sections.test-helper";
import { renderSections } from "../settingsHarness";
import { type ModuleCli, useModules } from "../store";
import { useModuleCliSection } from "./ModuleCliSection";

/** Création d’un module : ses outils en ligne de commande se déclarent, se modifient et se retirent. */
let declared: Record<string, { version?: string; install?: Record<string, string>; allow?: string[] }>;

function status(name: string, decl: (typeof declared)[string], fromSkill = false): ModuleCli {
  return {
    name,
    command: name,
    path: null,
    chosen: false,
    version: null,
    expected: decl.version ?? null,
    state: "missing",
    install: decl.install?.mac ?? null,
    installs: decl.install ?? {},
    allow: decl.allow ?? [],
    fromSkill,
  };
}

function setModule(readOnly: boolean) {
  useShell.setState({
    snapshot: { modules: [{ id: "courrier", name: "Courrier", readOnly }] } as unknown as Snapshot,
  });
}

beforeEach(() => {
  declared = {};
  useModules.setState({ cli: {}, failures: {} });
  setModule(false);
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    const params = (args ?? {}) as { name: string; decl: (typeof declared)[string] | null };
    if (command === "cli.list")
      return [
        ...Object.entries(declared).map(([name, decl]) => status(name, decl)),
        status("gh", { version: ">=2" }, true),
      ];
    if (command === "cli.declare") {
      if (params.decl) declared[params.name] = params.decl;
      else delete declared[params.name];
      return null;
    }
    throw new Error(`${command} : absent du test`);
  });
});

it("le créateur ajoute un outil, le modifie et le retire ; celui du skill ne se change pas", async () => {
  const user = userEvent.setup();
  renderSections(() => {
    const section = useModuleCliSection("courrier");
    return section ? [section] : [];
  });
  expect(await screen.findByText("Déclaré par le skill", { exact: false })).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Ajouter un outil" }));
  const dialog = await screen.findByRole("dialog");
  await user.type(within(dialog).getByRole("textbox", { name: /^Nom/ }), "gws");
  await user.type(within(dialog).getByRole("textbox", { name: /^Version attendue/ }), ">=0.4");
  await user.type(within(dialog).getByRole("textbox", { name: /^Installation sur Mac/ }), "brew install gws");
  await user.type(within(dialog).getByRole("textbox", { name: /^Commandes permises/ }), "gmail drive");
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.declare", {
    module: "courrier",
    name: "gws",
    decl: { version: ">=0.4", install: { mac: "brew install gws" }, allow: ["gmail", "drive"] },
  });
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  expect(await screen.findByText("Introuvable. Installation : brew install gws")).toBeInTheDocument();
  // Modifier : la fenêtre reprend la déclaration ; le nom ne change pas.
  await pressRowAction(user, "gws", "Modifier");
  const edit = await screen.findByRole("dialog");
  expect(within(edit).getByRole("textbox", { name: /^Nom/ })).toBeDisabled();
  expect(within(edit).getByRole("textbox", { name: /^Commandes permises/ })).toHaveValue("gmail drive");
  await user.click(within(edit).getByRole("button", { name: "Annuler" }));
  await pressRowAction(user, "gws", "Retirer");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.declare", { module: "courrier", name: "gws", decl: null });
  await waitFor(() =>
    expect(screen.queryByText("Introuvable. Installation : brew install gws")).not.toBeInTheDocument(),
  );
});

it("un refus du cœur reste dans la fenêtre", async () => {
  const user = userEvent.setup();
  const base = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "cli.declare") throw new Error("`cli.x.command` doit être un nom de programme");
    return base(command, args as never);
  });
  renderSections(() => {
    const section = useModuleCliSection("courrier");
    return section ? [section] : [];
  });
  await user.click(await screen.findByRole("button", { name: "Ajouter un outil" }));
  const dialog = await screen.findByRole("dialog");
  await user.type(within(dialog).getByRole("textbox", { name: /^Nom/ }), "x");
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  expect(await within(dialog).findByText(/doit être un nom de programme/)).toBeInTheDocument();
});

it("un module importé sans outil n’a pas de section", async () => {
  setModule(true);
  vi.mocked(invoke).mockResolvedValue([]);
  let section: unknown = "pas lu";
  renderSections(() => {
    section = useModuleCliSection("courrier");
    return [];
  });
  await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.list", { module: "courrier" }));
  await waitFor(() => expect(section).toBeNull());
});

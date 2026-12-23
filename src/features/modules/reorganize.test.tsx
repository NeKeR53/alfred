import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "../../lib/native";
import type { ModuleSummary, ResolvedPage, Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { renderSections } from "../space/sections.test-helper";
import { useModulePage } from "./page/ModuleSettings";
import type { SplitPlan } from "./reorganize";
import { resetModules, useModules } from "./store";

vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

vi.mock("../../lib/native", () => ({
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
}));

HTMLDialogElement.prototype.showModal = function showModal() {
  this.open = true;
};
HTMLDialogElement.prototype.close = function close() {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

function module(summary: Partial<ModuleSummary> & { id: string; name: string }): ModuleSummary {
  return {
    version: "0.1.0",
    description: "",
    readOnly: false,
    origin: null,
    hidden: false,
    requires: [],
    requiredBy: [],
    pages: 1,
    functions: 0,
    clients: [],
    webhooks: [],
    schedules: [],
    ...summary,
  };
}

function page(module: string, id: string, title: string): ResolvedPage {
  return {
    reference: `${module}/${id}`,
    module,
    id,
    title,
    icon: null,
    description: "",
    hidden: false,
    readOnly: false,
    missing: false,
    errors: [],
    uses: { clients: [], functions: [] },
    panel: null,
  };
}

/** Faux backend : deux modules locaux (Ventes, Notes) et un module installé (Achats). */
function desk() {
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  let modules = [
    module({ id: "ventes", name: "Ventes", pages: 2 }),
    module({ id: "notes", name: "Notes" }),
    module({
      id: "achats",
      name: "Achats",
      readOnly: true,
      origin: { marketplace: "equipe", version: "1.0.0", commit: "abc", detached: false, pinned: false },
    }),
  ];
  const snapshot = (): Snapshot => ({
    path: "/espace",
    name: "Démo",
    accent: null,
    sections: [
      {
        id: "ventes/principal",
        module: "ventes",
        label: "Ventes",
        icon: null,
        color: null,
        hidden: false,
        pages: [page("ventes", "factures", "Factures"), page("ventes", "archives", "Archives")],
      },
    ],
    settingsPages: [],
    modules,
    functions: [],
    bindings: {},
    problems: [],
  });
  const plan = (pages: string[]): SplitPlan => ({
    pages: pages.map((id) => `ventes/${id}`),
    functions: pages.includes("archives") ? ["archiver"] : [],
    sharedFunctions: ["formater"],
    sections: [],
    tables: pages.includes("archives") ? ["ventes_archives"] : [],
    problems: pages.includes("factures")
      ? [
          "La table « ventes_lignes » sert aux pages déplacées et à ce qui reste : une table n’appartient qu’à un module.",
        ]
      : [],
  });
  const backend = async (command: string, args: Record<string, unknown> = {}): Promise<unknown> => {
    calls.push({ command, args });
    switch (command) {
      case "space.snapshot":
        return snapshot();
      case "marketplace.list":
      case "marketplace.updates":
      case "marketplace.modules":
      case "marketplace.publications":
      case "vault.list":
      case "folders.list":
        return [];
      case "clients.list":
        return { clients: [], needs: [], redirectUri: null };
      case "python.envs":
        return { uv: true, envs: [] };
      case "ai.moduleProviders":
        return { modules: [] };
      case "ai.localModels":
        return { models: [] };
      case "ai.secret.list":
        return { models: { remote: [], harness: [] }, modules: [], service: null };
      case "settings.getMany":
        return {};
      case "cli.list":
        return [];
      case "modules.overview":
        return {
          modules: modules.map((item) => ({
            module: item.id,
            name: item.name,
            version: item.version,
            description: "",
            readOnly: item.readOnly,
            hidden: false,
            origin: {
              kind: item.origin ? "marketplace" : "local",
              name: item.origin ? "Équipe" : null,
              pinned: false,
              edited: false,
            },
            setup: { ready: true, left: 0, total: 0 },
            update: null,
            publications: [],
            share: null,
            status: { label: "Actif", tone: "success" },
          })),
        };
      case "modules.merge":
        modules = modules.filter((candidate) => candidate.id !== args.source);
        return { module: args.target, commit: "c1" };
      case "modules.splitPlan":
        return plan(args.pages as string[]);
      case "modules.split":
        modules = [...modules, module({ id: "archives", name: args.name as string })];
        return { module: "archives", commit: "c2" };
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  };
  vi.mocked(invoke).mockImplementation(backend as typeof invoke);
  useShell.setState({ snapshot: snapshot() });
  return calls;
}

/** La page d’un module, dans Réglages › Modules. */
async function openPage(module: string) {
  resetModules();
  renderSections(() => useModulePage(module), module);
  await act(() => useModules.getState().reload());
}

/** Une action de la page : son bouton dans la barre, ou son entrée dans « … » ; rien si elle n’y est pas. */
async function actionOf(user: ReturnType<typeof userEvent.setup>, name: string) {
  const direct = screen.queryByRole("button", { name });
  if (direct) return direct;
  const more = screen.queryAllByRole("button", { name: "Plus d'actions" })[0];
  if (more && !screen.queryByRole("menu")) await user.click(more);
  return screen.queryByRole("menuitem", { name });
}
const press = async (user: ReturnType<typeof userEvent.setup>, name: string) =>
  user.click((await actionOf(user, name)) as HTMLElement);

beforeEach(() => useNotifications.getState().clear());

describe("fusionner et scinder des modules", () => {
  it("fusionne un module local dans un autre, choisi parmi les modules locaux seulement", async () => {
    const user = userEvent.setup();
    const calls = desk();
    await openPage("notes");

    await press(user, "Fusionner avec…");
    const dialog = await screen.findByRole("dialog", { name: "Fusionner Notes" });
    await user.click(within(dialog).getByRole("button", { name: /Module qui l’accueille/ }));
    const options = await screen.findByRole("listbox");
    expect(within(options).queryByRole("option", { name: "Achats" })).toBeNull();
    await user.click(within(options).getByRole("option", { name: "Ventes" }));
    await user.click(within(dialog).getByRole("button", { name: "Fusionner" }));

    await waitFor(() => expect(useNotifications.getState().items[0]?.title).toBe("Notes fusionné dans Ventes"));
    expect(calls).toContainEqual({ command: "modules.merge", args: { source: "notes", target: "ventes" } });
  });

  it("un module installé ne propose ni fusion ni scission", async () => {
    const user = userEvent.setup();
    desk();
    await openPage("achats");
    expect(await actionOf(user, "Garder cette version")).toBeTruthy();
    expect(await actionOf(user, "Fusionner avec…")).toBeNull();
    expect(await actionOf(user, "Scinder…")).toBeNull();
  });

  it("scinde un module : montre ce qui part, bloque ce qui n’est pas sûr, puis crée le module", async () => {
    const user = userEvent.setup();
    const calls = desk();
    await openPage("ventes");

    await press(user, "Scinder…");
    const dialog = await screen.findByRole("dialog", { name: "Scinder Ventes" });
    const create = within(dialog).getByRole("button", { name: "Créer le module" });
    await user.type(within(dialog).getByRole("textbox", { name: "Nom du nouveau module" }), "Archives");

    await user.click(within(dialog).getByRole("checkbox", { name: "Factures" }));
    await within(dialog).findByText(/ventes_lignes/);
    expect(create).toBeDisabled();

    await user.click(within(dialog).getByRole("checkbox", { name: "Factures" }));
    await user.click(within(dialog).getByRole("checkbox", { name: "Archives" }));
    await within(dialog).findByText("Table ventes_archives (avec ses données)");
    expect(within(dialog).getByText("Fonction archiver")).toBeTruthy();
    expect(within(dialog).getByText("Fonction formater")).toBeTruthy();
    await waitFor(() => expect(create).toBeEnabled());
    await user.click(create);

    await waitFor(() => expect(useNotifications.getState().items[0]?.title).toBe("Module Archives créé"));
    expect(calls).toContainEqual({
      command: "modules.split",
      args: { module: "ventes", pages: ["archives"], name: "Archives" },
    });
  });
});

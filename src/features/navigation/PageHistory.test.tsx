import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { hoverRow } from "../../../tests/support/rows";
import { invoke } from "../../lib/native";
import type { Commit, ResolvedPage, Snapshot } from "../../lib/types";
import { AppShell } from "../../shell/AppShell";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { pressRowAction, renderWithSocle as render, renderSections } from "../space/sections.test-helper";
import { useNavigationSections } from "./NavigationSettings";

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
  frameBase: (base: string) => base,
  inTauri: false,
}));

HTMLDialogElement.prototype.showModal = function showModal() {
  this.open = true;
};
HTMLDialogElement.prototype.close = function close() {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

function page(id: string, title: string): ResolvedPage {
  return {
    reference: `suivi/${id}`,
    module: "suivi",
    id,
    title,
    icon: null,
    description: "",
    hidden: false,
    readOnly: false,
    missing: true,
    errors: [],
    uses: { clients: [], functions: [] },
    panel: null,
  };
}

const snapshot: Snapshot = {
  path: "/espace",
  name: "Espace",
  accent: null,
  sections: [
    {
      id: "suivi/principal",
      module: "suivi",
      label: "Suivi",
      icon: null,
      color: null,
      hidden: false,
      pages: [page("taches", "Tâches"), page("notes", "Notes")],
    },
  ],
  settingsPages: [],
  modules: [],
  functions: [],
  bindings: {},
  problems: [],
  layout: { sections: [] },
};

/** Faux dépôt : deux commits de l’utilisateur sur la page Tâches ; revenir en arrière n’en ajoute aucun. */
let history: Commit[];
const mockedInvoke = vi.mocked(invoke);

beforeEach(() => {
  history = [
    {
      id: "c2",
      message: "Tour d’agent : colonne échéance",
      date: "2026-11-12T10:00:00Z",
      files: ["modules/suivi/pages/taches.tsx"],
    },
    {
      id: "c1",
      message: "Tour d’agent : page Tâches",
      date: "2026-11-11T09:00:00Z",
      files: ["modules/suivi/module.json", "modules/suivi/pages/taches.tsx"],
    },
  ];
  useNotifications.setState({ items: [], toasts: [] });
  useShell.setState({ snapshot, view: { kind: "section", id: "suivi/principal" }, activeTab: {} });
  mockedInvoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "space.history") {
      return args.path === "modules/suivi/pages/taches.tsx" ? history : [];
    }
    if (command === "space.restoreFile") return null;
    if (command === "space.snapshot") return snapshot;
    return null;
  });
});

async function undoInDialog(dialog: HTMLElement, message: string) {
  const user = userEvent.setup();
  hoverRow(await within(dialog).findByText(message));
  await user.click(within(dialog).getByRole("button", { name: `Revenir à la version d’avant ${message}` }));
  await user.click(await screen.findByRole("button", { name: "Revenir à cette version" }));
  await waitFor(() =>
    expect(mockedInvoke).toHaveBeenCalledWith("space.restoreFile", {
      commit: "c2",
      path: "modules/suivi/pages/taches.tsx",
    }),
  );
  expect(mockedInvoke.mock.calls.some(([command]) => command === "space.undo" || command === "space.commit")).toBe(
    false,
  );
}

describe("historique d’une page", () => {
  it("depuis le menu de l’onglet : liste les commits de la page et remet la version d’avant l’un d’eux", async () => {
    const user = userEvent.setup();
    render(<AppShell agent={<p>Agent</p>} settingsTabs={[]} />);
    await user.click(screen.getByRole("button", { name: "Plus d'actions" }));
    await user.click(within(await screen.findByRole("menu")).getByRole("menuitem", { name: /Historique/ }));

    const dialog = await screen.findByRole("dialog", { name: "Historique de « Tâches »" });
    expect(mockedInvoke).toHaveBeenCalledWith("space.history", { path: "modules/suivi/pages/taches.tsx", limit: 100 });
    await undoInDialog(dialog, "Tour d’agent : colonne échéance");
    await waitFor(() => expect(useNotifications.getState().items[0]?.title).toBe("Version d’avant remise"));
  });

  it("depuis l’écran Navigation, avec un état vide pour une page jamais modifiée", async () => {
    const user = userEvent.setup();
    renderSections(useNavigationSections, "Ordre du menu");
    await pressRowAction(user, "Notes", "Historique de la page Notes");
    const empty = await screen.findByRole("dialog", { name: "Historique de « Notes »" });
    await within(empty).findByText("Aucune version enregistrée pour cette page");
    await user.click(within(empty).getByRole("button", { name: "Fermer" }));

    await pressRowAction(user, "Tâches", "Historique de la page Tâches");
    await undoInDialog(
      await screen.findByRole("dialog", { name: "Historique de « Tâches »" }),
      "Tour d’agent : colonne échéance",
    );
  });
});

import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { hoverRow } from "../../../tests/support/rows";
import { invoke, onNativeEvent } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { useShell } from "../../shell/store";
import type { Grant } from "../space/SpaceSettings";
import { pressRowAction, renderSections } from "../space/sections.test-helper";
import { useAccessSections } from "./AccessSettings";

// jsdom n’implémente pas les modales natives.
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

let grants: Grant[];
let folders: Array<Record<string, string>>;
let calls: Array<{ command: string; args: Record<string, unknown> }>;
let listeners: Map<string, Array<(payload: unknown) => void>>;

/** Envoie un événement du cœur, puis laisse passer le regroupement de 250 ms. */
async function emit(name: string, payload: unknown = null) {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  for (const listener of listeners.get(name) ?? []) listener(payload);
  await act(async () => {
    vi.advanceTimersByTime(300);
  });
  vi.useRealTimers();
}

const snapshot = {
  path: "/espace",
  name: "Atelier",
  sections: [
    {
      id: "ventes/main",
      module: "ventes",
      label: "Ventes",
      pages: [{ reference: "ventes/tableau", module: "ventes", id: "tableau", title: "Tableau des ventes" }],
    },
  ],
  settingsPages: [],
  modules: [{ id: "ventes", name: "Ventes", clients: [{ id: "jira", label: "Jira de l’équipe" }] }],
} as unknown as Snapshot;

beforeEach(() => {
  calls = [];
  listeners = new Map();
  grants = [{ subject: "page:ventes/tableau", resource: "client:jira", grantedAt: "2026-11-11T08:00:00Z" }];
  folders = [
    {
      module: "ventes",
      id: "factures",
      label: "Factures",
      path: "/Users/test/Factures",
      grantedAt: "2026-11-03T08:00:00Z",
      grantedBy: "agent",
    },
  ];
  useShell.setState({ snapshot });
  vi.mocked(onNativeEvent).mockImplementation((name: string, handler: (payload: unknown) => void) => {
    listeners.set(name, [...(listeners.get(name) ?? []), handler]);
    return () => {};
  });
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    switch (command) {
      case "grants.list":
        return grants;
      case "grants.revoke":
        grants = [];
        return null;
      case "folders.listAll":
        return folders;
      case "folders.revoke":
        folders = [];
        return null;
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  });
});

it("retire un accès accordé ; la liste se relit à l’événement du cœur, sans bouton Actualiser", async () => {
  const user = userEvent.setup();
  renderSections(useAccessSections, "Accès");
  // Le demandeur et la ressource sont nommés comme l’utilisateur les connaît.
  const access = await screen.findByRole("grid", { name: "Accès accordés" });
  const named = "Page « Tableau des ventes » (module Ventes) · Client « Jira de l’équipe »";
  expect(within(access).getByText(named)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Actualiser les accès" })).toBeNull();
  // L’action reprend l’accès entier : la page et le client.
  hoverRow(within(access).getByText(named));
  await user.click(within(access).getByRole("button", { name: `Retirer l’accès ${named}` }));
  const dialog = await screen.findByRole("alertdialog");
  await user.click(within(dialog).getByRole("button", { name: "Retirer" }));
  await waitFor(() =>
    expect(calls.at(-1)).toEqual({
      command: "grants.revoke",
      args: { subject: "page:ventes/tableau", resource: "client:jira" },
    }),
  );
  // L’action ne relit pas : c’est l’événement qui le fait.
  await emit("grants:changed");
  expect(await screen.findByText("Aucun accès accordé")).toBeInTheDocument();
  expect(calls.filter((call) => call.command === "grants.list")).toHaveLength(2);
});

it("montre les dossiers du poste de tous les modules et en retire un", async () => {
  const user = userEvent.setup();
  renderSections(useAccessSections, "Accès");
  expect(await screen.findByText("Factures")).toBeInTheDocument();
  expect(screen.getByText(/\/Users\/test\/Factures · module Ventes · accordé par l’agent le/)).toBeInTheDocument();
  await pressRowAction(user, "Factures", "Retirer l’accès à Factures");
  const dialog = await screen.findByRole("alertdialog");
  await user.click(within(dialog).getByRole("button", { name: "Retirer l’accès" }));
  await waitFor(() =>
    expect(calls.at(-1)).toEqual({ command: "folders.revoke", args: { module: "ventes", folder: "factures" } }),
  );
  await emit("folders:revoked", { module: "ventes", folder: "factures" });
  expect(await screen.findByText("Aucun dossier de l’ordinateur n’est accordé à un module.")).toBeInTheDocument();
});

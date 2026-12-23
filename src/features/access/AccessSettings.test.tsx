import { act, screen, waitFor } from "@testing-library/react";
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

import { invoke, onNativeEvent } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useModules } from "../modules/store";
import type { Grant } from "../space/SpaceSettings";
import { renderSections } from "../space/sections.test-helper";
import { useAccessSections } from "./AccessSettings";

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
  useModules.setState({ accounts: undefined });
  useNotifications.getState().clear();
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
      case "grants.restore":
        grants = [{ ...(args as unknown as Grant), grantedAt: "2026-11-11T08:00:00Z" }];
        return null;
      case "folders.grant":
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

const undo = () =>
  useNotifications
    .getState()
    .items.find((item) => item.action?.label === "Annuler")
    ?.action?.run();

it("retire un accès d’un clic ; « Annuler » le remet ; la liste suit l’événement du cœur", async () => {
  const user = userEvent.setup();
  renderSections(useAccessSections, "Accès");
  // Le module et la ressource sont nommés comme l’utilisateur les connaît.
  expect(await screen.findByText("Ventes")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /Retirer.*Jira de l’équipe/ }));
  const jira = { subject: "page:ventes/tableau", resource: "client:jira" };
  await waitFor(() => expect(calls.at(-1)).toEqual({ command: "grants.revoke", args: jira }));
  // L’action ne relit pas : c’est l’événement qui le fait.
  await emit("grants:changed");
  await waitFor(() => expect(screen.queryByText("Jira de l’équipe")).toBeNull());
  expect(calls.filter((call) => call.command === "grants.list")).toHaveLength(2);
  act(() => undo());
  await waitFor(() => expect(calls.at(-1)).toEqual({ command: "grants.restore", args: jira }));
  await emit("grants:changed");
  expect(await screen.findByText("Jira de l’équipe")).toBeInTheDocument();
});

it("retire un dossier de l’ordinateur ; « Annuler » le redonne sous son nom", async () => {
  const user = userEvent.setup();
  renderSections(useAccessSections, "Accès");
  await user.click(await screen.findByRole("button", { name: /Retirer.*Factures/ }));
  await waitFor(() =>
    expect(calls.at(-1)).toEqual({ command: "folders.revoke", args: { module: "ventes", folder: "factures" } }),
  );
  act(() => undo());
  await waitFor(() =>
    expect(calls.at(-1)).toEqual({
      command: "folders.grant",
      args: { module: "ventes", path: "/Users/test/Factures", label: "Factures" },
    }),
  );
});

it("un compte dont le module se sert se montre sans croix ; accordé aussi, il n’a qu’une puce", async () => {
  useModules.setState({
    accounts: {
      clients: {
        clients: [
          { id: "jira", label: "Jira de l’équipe", usedBy: [{ module: "ventes" }] },
          { id: "banque", label: "Banque", usedBy: [{ module: "ventes" }, { module: "ventes" }] },
        ],
      },
      vault: [],
    } as never,
  });
  renderSections(useAccessSections, "Accès");
  expect(await screen.findByRole("button", { name: /Retirer.*Jira/ })).toBeInTheDocument();
  expect(screen.getAllByText("Jira de l’équipe")).toHaveLength(1);
  expect(screen.getAllByText("Banque")).toHaveLength(1);
  expect(screen.queryByRole("button", { name: /Retirer.*Banque/ })).toBeNull();
});

it("une lecture en échec le dit, et garde ce que l’autre a lu ; aucune lecture n’est prise pour « aucun accès »", async () => {
  const answer = vi.mocked(invoke).getMockImplementation() as typeof invoke;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "grants.list") throw new Error("base illisible");
    return answer(command, args);
  });
  const { unmount } = renderSections(useAccessSections, "Accès");
  expect(await screen.findByText("base illisible")).toBeInTheDocument();
  expect(screen.getByText("Factures")).toBeInTheDocument();
  unmount();
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  renderSections(useAccessSections, "Accès");
  expect(screen.queryByText("Aucun module ne touche à vos dossiers ni à vos comptes.")).toBeNull();
});

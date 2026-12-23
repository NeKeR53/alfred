import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { pressRowAction, renderSections } from "../space/sections.test-helper";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: vi.fn(() => () => undefined),
}));

import { useNotifications } from "../../shell/notifications";
import { useComposerDrafts } from "../agent/drafts";
import type { Conversation } from "../agent/model";
import { useAgents } from "../agent/store";
import { useArchivedSection } from "./ArchivedConversations";

HTMLDialogElement.prototype.showModal = function showModal() {
  this.open = true;
};
HTMLDialogElement.prototype.close = function close() {
  this.open = false;
};

function archived(id: string, title: string, updatedAt: number, archivedAt?: number): Conversation {
  return {
    id,
    title,
    provider: "codex",
    cwd: "/espace",
    autonomy: "ask",
    createdAt: 0,
    updatedAt,
    archived: true,
    unread: false,
    started: true,
    turns: [],
    ...(archivedAt === undefined ? {} : { archivedAt }),
  } as Conversation;
}

let database: Record<string, Conversation>;

beforeEach(() => {
  // « Factures » a été mise à jour en dernier, mais « Notes » a été archivée après elle.
  database = {
    a: archived("a", "Factures", Date.UTC(2026, 10, 10), Date.UTC(2026, 10, 11, 9, 30)),
    b: archived("b", "Notes", Date.UTC(2026, 10, 1), Date.UTC(2026, 10, 12, 14, 0)),
    c: archived("c", "Ancienne", Date.UTC(2026, 9, 1)),
  };
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "conversations.list") return Object.values(database).map(({ turns: _turns, ...header }) => header);
    if (command === "conversations.get") return structuredClone(database[args.id as string] ?? null);
    if (command === "conversations.save") {
      const conversation = args.conversation as Conversation;
      database[conversation.id] = structuredClone(conversation);
      return null;
    }
    if (command === "conversations.delete") {
      delete database[args.id as string];
      return null;
    }
    return null;
  });
  useNotifications.setState({ items: [], toasts: [] });
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: false });
});

const show = () =>
  renderSections(() => {
    const section = useArchivedSection();
    return section ? [section] : [];
  }, "Agents");

const titles = () =>
  [...document.querySelectorAll<HTMLElement>("[data-setting]")].map((item) => item.textContent ?? "");

const lastNotification = () => useNotifications.getState().items[0];

it("trie par date d’archivage et l’affiche, la date de mise à jour servant aux plus anciennes", async () => {
  show();
  await screen.findByText("Notes");
  const rows = titles();
  expect(rows.map((row) => /Notes|Factures|Ancienne/.exec(row)?.[0])).toEqual(["Notes", "Factures", "Ancienne"]);
  expect(rows[0]).toMatch(/12 nov\. 2026/);
  expect(screen.getByRole("heading", { name: "Conversations archivées" })).toBeInTheDocument();
  // Comme dans OneApp : restaurer ou supprimer, rien d’autre ; l’origine n’est pas rappelée.
  expect(screen.queryByRole("button", { name: /^Ouvrir / })).toBeNull();
});

it("restaure avec une notification, et supprime définitivement après confirmation", async () => {
  const clear = vi.spyOn(useComposerDrafts.getState(), "clear");
  show();
  const user = userEvent.setup();
  await screen.findByText("Notes");
  await pressRowAction(user, "Notes", "Reprendre");
  await waitFor(() => expect(database.b.archived).toBe(false));
  expect(lastNotification()).toMatchObject({
    title: "Conversation restaurée",
    description: "Notes est de nouveau dans la page Agent.",
  });

  await pressRowAction(user, "Factures", "Supprimer définitivement");
  const dialog = await screen.findByRole("alertdialog", { name: "Supprimer définitivement « Factures » ?" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Supprimer définitivement" }));
  await waitFor(() => expect(database.a).toBeUndefined());
  // Son brouillon part avec elle, comme `deleteChatDraft` dans OneApp.
  await waitFor(() => expect(clear).toHaveBeenCalledWith("a"));
  expect(lastNotification()).toMatchObject({ title: "Conversation supprimée", description: "Factures" });
  // Une seule conversation archivée : plus de « Tout supprimer ».
  expect(screen.queryByRole("menuitem", { name: "Tout supprimer" })).toBeNull();
});

it("« Tout supprimer » efface toutes les conversations archivées après confirmation", async () => {
  show();
  // Action destructrice : dans le menu « … » de la section (D-115).
  await screen.findByText("Notes");
  fireEvent.click(screen.getByRole("button", { name: "Plus d'actions" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Tout supprimer" }));
  const dialog = await screen.findByRole("alertdialog", { name: "Supprimer les 3 conversations archivées ?" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Tout supprimer" }));
  await waitFor(() => expect(Object.keys(database)).toEqual([]));
  expect(lastNotification()).toMatchObject({
    title: "Conversations supprimées",
    description: "3 conversations effacées.",
  });
  // Plus rien d’archivé : la section s’en va.
  await waitFor(() => expect(screen.queryByRole("heading", { name: "Conversations archivées" })).toBeNull());
});

it("montre les six dernières, puis toutes à la demande", async () => {
  database = Object.fromEntries(
    Array.from({ length: 8 }, (_, index) => [
      `n${index}`,
      archived(`n${index}`, `Échange ${index}`, index, Date.UTC(2026, 10, index + 1)),
    ]),
  );
  const user = userEvent.setup();
  show();
  await screen.findByText("Échange 7");
  expect(titles()).toHaveLength(6);
  await user.click(screen.getByRole("button", { name: "Tout voir (8)" }));
  expect(titles()).toHaveLength(8);
});

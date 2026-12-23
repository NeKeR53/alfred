import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { hoverRow } from "../../../tests/support/rows";
import type { Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useArchivedSection } from "../agentSettings/ArchivedConversations";
import { renderSections } from "../space/sections.test-helper";
import type { Conversation } from "./model";
// « Échanges passés » (`lazy()` dans AgentPage) déjà chargé : dans la suite complète, sa première transformation par
// Vitest dépassait l’attente de `findByRole`. La fenêtre se monte toujours par son `Suspense`.
import "./PastExchanges";
import {
  AgentPageWithTracking,
  chooseConversationAction,
  findConversationTitle,
  MainAgentPage,
  render,
} from "./socle.test-helper";
import { useAgents } from "./store";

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

function stored(id: string, title: string, updatedAt: number): Conversation {
  return {
    id,
    title,
    provider: "claude",
    cwd: "/espace",
    autonomy: "ask",
    createdAt: updatedAt,
    updatedAt,
    archived: false,
    unread: false,
    started: true,
    turns: [
      {
        id: `${id}-t1`,
        user: { text: `Bonjour ${title}`, attachments: [], contexts: [] },
        items: [],
        status: "done",
        startedAt: updatedAt,
        endedAt: updatedAt,
      },
    ],
  };
}

/** Faux backend des conversations : ce qu’enregistre `conversations.save` est ce que relit la liste. */
let database: Record<string, Conversation>;

beforeEach(() => {
  sessionStorage.clear();
  // « Notes » est le titre gardé du fil d’Alfred, montré « Alfred » (AP-121) ; « Factures », un échange d’avant le fil : lui seul se renomme et s’archive.
  database = { c1: stored("c1", "Factures", 2_000), c2: { ...stored("c2", "Notes", 1_000), thread: true } };
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "conversations.list")
      return Object.values(database)
        .sort((a, b) => b.updatedAt - a.updatedAt)
        .map(({ turns: _turns, ...header }) => header);
    if (command === "conversations.get") return structuredClone(database[args.id as string] ?? null);
    if (command === "conversations.save") {
      const conversation = args.conversation as Conversation;
      database[conversation.id] = structuredClone(conversation);
      return null;
    }
    return null;
  });
  useNotifications.setState({ items: [], toasts: [] });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    view: { kind: "agent" },
  });
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: false });
});

describe("conversations d’agent", () => {
  it("renomme, marque comme non lue, archive (avec annulation) puis retrouve et restaure", async () => {
    render(<AgentPageWithTracking />);
    await findConversationTitle("Alfred");
    await act(() => useAgents.getState().open("c1"));
    await findConversationTitle("Factures");
    // Renommer depuis le menu de la conversation.
    await chooseConversationAction("Renommer");
    const input = await screen.findByRole("textbox", { name: "Nom de la conversation" });
    fireEvent.change(input, { target: { value: "Factures de novembre" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(database.c1.title).toBe("Factures de novembre"));
    await findConversationTitle("Factures de novembre");

    // Marquer comme non lue : la page passe à l’autre conversation, la première reste « à consulter ».
    await chooseConversationAction("Marquer comme non lue");
    await findConversationTitle("Alfred");
    expect(database.c1.unread).toBe(true);
    expect(useAgents.getState().headers.find((header) => header.id === "c1")?.unread).toBe(true);

    // Archiver, puis annuler depuis la notification.
    fireEvent.click(screen.getAllByRole("button", { name: "Archiver Alfred" })[0]);
    await waitFor(() => expect(database.c2.archived).toBe(true));
    // La notification porte « Annuler » ; la coquille la montre en toast.
    const archived = useNotifications.getState().items.find((item) => item.title === "Conversation archivée");
    expect(archived?.action?.label).toBe("Annuler");
    act(() => archived?.action?.run());
    await waitFor(() => expect(database.c2.archived).toBe(false));

    // Archiver depuis sa ligne de la liste, puis la retrouver dans les Réglages et la restaurer.
    const panel = await screen.findByLabelText("Suivi des conversations");
    // Le fil archivé, « Factures » est devenue le fil d’Alfred à sa place : « Notes », plus ancienne, est la dernière.
    const [line] = (await within(panel).findAllByRole("row", { name: "Alfred" })).slice(-1);
    hoverRow(line);
    fireEvent.click(await within(line).findByRole("button", { name: "Archiver Alfred" }));
    await waitFor(() => expect(database.c2.archived).toBe(true));
    const settings = renderSections(() => {
      const section = useArchivedSection();
      return section ? [section] : [];
    }, "Agents");
    const rows = within(settings.container);
    fireEvent.click(await rows.findByRole("button", { name: "Reprendre" }));
    await waitFor(() => expect(database.c2.archived).toBe(false));
    await waitFor(() => expect(rows.queryByRole("button", { name: "Reprendre" })).toBeNull());
  });

  it("« Échanges passés » : absent sans archive ; il liste les mois et ouvre une archive en lecture seule (AP-122)", async () => {
    const archive = (month: string, at: number) => ({
      ...stored(`c2-${month}`, month, at),
      archive: { of: "c2", month, part: 1 },
    });
    database = {
      c2: { ...stored("c2", "Notes", 9_000), thread: true, archivedUntil: 2_000 },
      "c2-2026-10": archive("2026-10", 1_000),
      "c2-2026-11": archive("2026-11", 2_000),
    };
    render(<MainAgentPage />);
    await waitFor(() => expect(useAgents.getState().activeId).toBe("c2"));
    await chooseConversationAction("Échanges passés");
    const modal = within(await screen.findByRole("dialog", { name: "Échanges passés" }));
    const rows = await modal.findAllByRole("row");
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining("novembre 2026"),
      expect.stringContaining("octobre 2026"),
    ]);
    await userEvent.setup().click(rows[0]);
    await waitFor(() => expect(useAgents.getState().activeId).toBe("c2-2026-11"));
    expect(await screen.findByText("Bonjour 2026-11")).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).toBeNull();
    // Elle se lit ; la suite s’écrit dans le fil.
    expect(screen.queryByRole("textbox")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Revenir au fil" }));
    await waitFor(() => expect(useAgents.getState().activeId).toBe("c2"));
    expect(await screen.findByRole("textbox")).toBeInTheDocument();
  });
});

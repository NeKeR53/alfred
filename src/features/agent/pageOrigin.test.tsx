import { act, renderHook, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Snapshot } from "../../lib/types";
import { agentZoneRows } from "../../shell/agentZone";
import { useShell } from "../../shell/store";
import type { Conversation, ConversationHeader } from "./model";
import { isPageConversation, listedConversations } from "./pageOrigin";
import { AgentPageWithTracking, findConversationTitle, render } from "./socle.test-helper";
import { useAgents } from "./store";
import { useAgentSummary } from "./summary";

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
vi.mock("./harness", async (original) => ({
  ...(await original<typeof import("./harness")>()),
  listModels: vi.fn(async () => []),
}));

const conversation = (id: string, at: number, patch: Partial<Conversation> = {}): Conversation => ({
  id,
  title: `Titre ${id}`,
  provider: "claude",
  cwd: "/espace",
  autonomy: "ask",
  createdAt: at,
  updatedAt: at,
  archived: false,
  unread: false,
  started: true,
  turns: [
    {
      id: `${id}-t`,
      user: { text: `Question ${id}`, attachments: [], contexts: [] },
      items: [],
      status: "done",
      startedAt: at,
      endedAt: at,
    },
  ],
  ...patch,
});
const header = (source: Conversation): ConversationHeader => {
  const { turns: _turns, ...rest } = source;
  return rest;
};
const page = { reference: "docs/questions", title: "Questions", agent: true };
// La plus récente est une conversation de page : elle ne doit pas s’ouvrir d’elle-même.
const all = [
  conversation("libre", 1),
  conversation("lancee", 2, { origin: { reference: "docs/x", title: "X" } }),
  conversation("page", 9, { origin: page, coordinator: true, unread: true }),
  conversation("delegue", 8, { parent: "page", unread: true }),
  conversation("archivee", 7, { origin: page, archived: true }),
];
const realLoad = useAgents.getState().load;

beforeEach(() => {
  sessionStorage.clear();
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "conversations.list") return [...all].sort((a, b) => b.updatedAt - a.updatedAt).map(header);
    if (command === "conversations.get") return structuredClone(all.find((item) => item.id === args.id) ?? null);
    if (command === "agentWorkspace.gitSummary")
      return { root: "/espace", files: [], additions: 0, deletions: 0, truncated: false };
    return null;
  });
  useShell.setState({
    snapshot: { path: "/espace", name: "E", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    view: { kind: "agent" },
  });
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: false, load: realLoad });
});

describe("conversations de page hors des listes globales", () => {
  it("les conversations de page et leurs délégués ; une tâche lancée par une page (`startAgent`) reste listée", () => {
    const headers = all.map(header);
    const byId = new Map(headers.map((item) => [item.id, item]));
    expect(headers.filter((item) => isPageConversation(item, byId)).map((item) => item.id)).toEqual([
      "page",
      "delegue",
      "archivee",
    ]);
    expect(listedConversations(headers).map((item) => item.id)).toEqual(["libre", "lancee"]);
  });

  it("un délégué dont la coordinatrice n’existe plus, ou un cycle, reste lisible", () => {
    const orphan = header(conversation("o", 1, { parent: "absente" }));
    const left = header(conversation("g", 1, { parent: "d" }));
    const right = header(conversation("d", 1, { parent: "g" }));
    expect(listedConversations([orphan, left, right])).toHaveLength(3);
  });

  it("menu et pastille", () => {
    const rows = agentZoneRows(all.map(header), () => "idle");
    expect(rows.map((row) => row.id)).toEqual(["lancee", "libre"]);
    useAgents.setState({ headers: all.map(header) });
    expect(renderHook(() => useAgentSummary()).result.current).toBeUndefined();
  });

  it("page Agent : ni listée ni ouverte d’elle-même, mais « Ouvrir dans la page Agent » l’affiche", async () => {
    render(<AgentPageWithTracking />);
    await findConversationTitle("Titre lancee");
    expect(screen.queryByText(/Titre page/)).toBeNull();
    expect(screen.queryByText(/Titre delegue/)).toBeNull();
    await act(() => useAgents.getState().show("page"));
    await findConversationTitle("Titre page");
    expect(await screen.findByText("Question page")).toBeInTheDocument();
    expect(within(document.body).queryByRole("row", { name: /Titre page/ })).toBeNull();
    // Archivée, elle laisse la place à une conversation listée.
    await act(() => useAgents.getState().archive("page"));
    await waitFor(() => expect(useAgents.getState().activeId).toBe("lancee"));
  });

  it("marquée non lue, elle cède la place à une conversation listée", async () => {
    render(<AgentPageWithTracking />);
    await findConversationTitle("Titre lancee");
    await act(() => useAgents.getState().show("libre"));
    await act(() => useAgents.getState().markUnread("libre"));
    expect(useAgents.getState().activeId).toBe("lancee");
  });
});

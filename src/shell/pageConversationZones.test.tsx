import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { hoverRow } from "../../tests/support/rows";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn() };
});
vi.mock("../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: () => () => undefined,
  inTauri: false,
}));

import type { ConversationHeader } from "../features/agent/model";
import type { ResolvedPage, Snapshot } from "../lib/types";
import { ALFRED_MESSAGE } from "../sdk/protocol";
import { AppShell } from "./AppShell";
import { agentZoneRows } from "./agentZone";
import { useMenuZones } from "./menuZones";
import { PageFrame } from "./PageFrame";
import { openPageConversation, pageConversationSections } from "./pageConversationZones";
import { revealInPage, takeReveal } from "./pageReveal";
import { useShell } from "./store";
import type { PageConversationZones } from "./types";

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
    missing: true,
    errors: [],
    uses: {},
    panel: null,
  };
}

function fixture(): Snapshot {
  return {
    path: "/espace",
    name: "Espace",
    accent: null,
    sections: [
      {
        id: "docs/principal",
        module: "docs",
        label: "Documents",
        icon: "file",
        color: null,
        hidden: false,
        pages: [page("docs", "editeur", "Éditeur"), page("docs", "relecture", "Relecture")],
      },
    ],
    settingsPages: [],
    modules: [],
    functions: [],
    bindings: {},
    problems: [],
    layout: { sections: [] },
  };
}

const conv = (id: string, updatedAt: number, extra: Partial<ConversationHeader> = {}) =>
  ({
    id,
    title: `Titre ${id}`,
    provider: "claude",
    createdAt: updatedAt,
    updatedAt,
    archived: false,
    started: true,
    unread: false,
    ...extra,
  }) as unknown as ConversationHeader;

const editeur = (document?: { id: string; title: string }) => ({
  reference: "docs/editeur",
  title: "Ancien titre",
  agent: true,
  ...(document ? { document } : {}),
});
const relecture = { reference: "docs/relecture", title: "Relecture", agent: true };

const headers = [
  conv("general", 9),
  conv("e1", 3, { origin: editeur({ id: "d1", title: "Contrat" }) }),
  conv("e2", 5, { origin: editeur({ id: "d1", title: "Contrat" }) }),
  conv("e3", 4, { origin: editeur() }),
  conv("e4", 2, { origin: editeur({ id: "d2", title: "Devis" }) }),
  conv("r1", 8, { origin: relecture }),
  conv("archivee", 10, { origin: relecture, archived: true }),
  conv("brouillon", 11, { origin: relecture, started: false }),
  conv("vide", 12, { origin: { reference: "docs/vide", title: "Vide", agent: true }, archived: true }),
];

beforeEach(() => {
  localStorage.clear();
  useShell.setState({
    snapshot: fixture(),
    view: { kind: "agent" },
    activeTab: {},
    activeEntry: {},
    pageConversation: {},
    forked: null,
    sidebarCollapsed: false,
    info: { pageBase: "alfred-page://localhost" },
  } as never);
  useMenuZones.setState({ zones: {} });
  native.invoke.mockReset().mockImplementation(async (command: string, args: { module?: string }) => {
    if (command === "menuZones.list") return {};
    if (command === "badges.list") return {};
    if (command === "pages.frameKey") return { key: `cle-${args.module}` };
    return null;
  });
});

describe("sections des conversations de page", () => {
  it("une section par page, dans l’ordre alphabétique comme les produits de OneApp, titrée par la page ; sans archivées ni brouillons", () => {
    const sections = pageConversationSections(headers, () => "idle", fixture());
    expect(sections.map((section) => [section.reference, section.title])).toEqual([
      ["docs/editeur", "Éditeur"],
      ["docs/relecture", "Relecture"],
    ]);
    expect(sections[1].rows.map((row) => row.id)).toEqual(["r1"]);
  });

  it("range les conversations par création, ou par activité récente quand l’utilisateur le choisit", () => {
    const later = [
      conv("a", 1, { origin: relecture, updatedAt: 9 }),
      conv("b", 2, { origin: relecture, updatedAt: 3 }),
    ];
    const ids = (order: "created" | "activity") =>
      pageConversationSections(later, () => "idle", fixture(), order)[0].rows.map((row) => row.id);
    expect(ids("created")).toEqual(["b", "a"]);
    expect(ids("activity")).toEqual(["a", "b"]);
  });

  it("un seul niveau : le document en gris plutôt qu’un nœud", () => {
    const page = pageConversationSections(headers, () => "idle", fixture()).find(
      (section) => section.reference === "docs/editeur",
    ) as ReturnType<typeof pageConversationSections>[number];
    expect(page.rows.map((row) => [row.id, row.meta, row.children])).toEqual([
      ["e2", "Contrat", undefined],
      ["e3", undefined, undefined],
      ["e1", "Contrat", undefined],
      ["e4", "Devis", undefined],
    ]);
    // Renommer et Archiver, sans fenêtre.
    expect(page.rows[1].actions?.map((action) => action.id)).toEqual(["rename", "archive"]);
  });

  it("cas signalé : section, agent puis sous-agent deviennent la section et ses conversations sur un niveau", () => {
    // Page « Présentation », document « Présentation », coordinatrice et son délégué.
    const presentation = {
      reference: "docs/editeur",
      title: "Présentation",
      agent: true,
      document: { id: "presentation", title: "Présentation" },
    };
    const snapshot = fixture();
    snapshot.sections[0].pages[0] = page("docs", "editeur", "Présentation");
    const [section] = pageConversationSections(
      [
        conv("p1", 1, { origin: presentation, title: "Plan des diapositives", coordinator: true }),
        conv("p2", 2, { parent: "p1", taskKey: "t1", title: "Recherche · délégué" }),
      ],
      () => "idle",
      snapshot,
    );
    expect(section.title).toBe("Présentation");
    expect(section.rows.map((row) => [row.id, row.label, row.meta, row.children])).toEqual([
      ["p1", "Plan des diapositives", undefined, undefined],
      ["p2", "Recherche", "Délégué de Plan des diapositives", undefined],
    ]);
  });

  it("garde le titre de l’origine quand la page n’est plus dans l’espace", () => {
    const sections = pageConversationSections(
      [conv("x", 1, { origin: { reference: "autre/page", title: "Page partie", agent: true } })],
      () => "idle",
      fixture(),
    );
    expect(sections.map((section) => section.title)).toEqual(["Page partie"]);
  });

  it("restent hors de la zone Alfred", () => {
    expect(agentZoneRows(headers, () => "idle").map((row) => row.id)).toEqual(["general"]);
  });
});

describe("dans le menu de gauche", () => {
  const zones = (onOpen = vi.fn(), onAction = vi.fn()): PageConversationZones => ({
    sections: pageConversationSections(headers, () => "idle", fixture()),
    onOpen,
    onAction,
  });
  const shell = (pageConversations: PageConversationZones) =>
    render(
      <AppShell
        agent={<div>Agent</div>}
        settingsTabs={[]}
        agentAvailable
        agentZone={{ rows: agentZoneRows(headers, () => "idle"), onOpen: vi.fn(), onAction: vi.fn() }}
        pageConversations={pageConversations}
      />,
    );

  it("la zone des conversations générales s’appelle « Alfred », suivie d’une section par page", async () => {
    shell(zones());
    const titles = (await screen.findAllByRole("treegrid")).map((tree) => tree.getAttribute("aria-label"));
    expect(titles).toEqual(expect.arrayContaining(["Alfred", "Relecture", "Éditeur"]));
    expect(titles.indexOf("Alfred")).toBeLessThan(titles.indexOf("Éditeur"));
    expect(titles.indexOf("Éditeur")).toBeLessThan(titles.indexOf("Relecture"));
    expect(titles).not.toContain("Conversations");
    expect(titles).not.toContain("Vide");
  });

  it("un clic sur une conversation l’ouvre ; aucune ligne de document", async () => {
    const user = userEvent.setup();
    const onOpen = vi.fn();
    shell(zones(onOpen));
    await user.click(await screen.findByRole("row", { name: /^Titre e1/ }));
    expect(onOpen).toHaveBeenLastCalledWith("e1");
    await user.click(screen.getByRole("row", { name: /^Titre e4/ }));
    expect(onOpen).toHaveBeenLastCalledWith("e4");
    expect(screen.queryByRole("row", { name: /^Devis/ })).toBeNull();
  });

  it("« Archiver » au survol archive la conversation de page", async () => {
    const user = userEvent.setup();
    const onAction = vi.fn();
    shell(zones(vi.fn(), onAction));
    const row = await screen.findByRole("row", { name: /^Titre r1/ });
    await user.click(within(hoverRow(row)).getByRole("button", { name: "Archiver Titre r1", hidden: true }));
    expect(onAction).toHaveBeenCalledWith("r1", "archive");
  });
});

describe("ouvrir une conversation de page", () => {
  it("ouvre sa page, la lui fait montrer depuis la conversation affichée, avec son document", () => {
    useShell.setState({ pageConversation: { "docs/editeur": "e3" } });
    const e1 = headers.find((header) => header.id === "e1") as ConversationHeader;
    openPageConversation(e1, headers);
    const state = useShell.getState();
    expect(state.view).toEqual({ kind: "section", id: "docs/principal" });
    expect(state.activeTab["docs/principal"]).toBe("docs/editeur");
    expect(state.pageConversation["docs/editeur"]).toBe("e1");
    expect(state.forked).toEqual({ page: "docs/editeur", from: "e3", to: "e1" });
    expect(takeReveal("docs/editeur")).toEqual({ conversation: "e1", document: "d1" });
  });

  it("le cadre de la page reçoit l’action d’emplacement dès qu’il déclare sa conversation", async () => {
    const reference = "docs/editeur";
    const { container } = render(<PageFrame page={page("docs", "editeur", "Éditeur")} kind="page" />);
    await waitFor(() => expect(container.querySelector("iframe")).not.toBeNull());
    const target = (container.querySelector("iframe") as HTMLIFrameElement).contentWindow as Window;
    const posted = vi.spyOn(target, "postMessage");
    revealInPage(reference, { conversation: "e1", document: "d1" });
    const rect = { x: 0, y: 0, width: 400, height: 400 };
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", {
          source: target,
          data: {
            alfred: ALFRED_MESSAGE,
            kind: "event",
            name: "agentSlot",
            payload: { slot: "e7", kind: "conversation", conversation: "e3", rect, visible: rect },
          },
        }),
      );
    });
    await waitFor(() =>
      expect(posted).toHaveBeenCalledWith(
        {
          alfred: ALFRED_MESSAGE,
          kind: "event",
          name: "agentSlotAction",
          payload: { slot: "e7", open: "e1", document: "d1" },
        },
        "*",
      ),
    );
    // Rendue une fois : elle ne se rejoue pas.
    expect(takeReveal(reference)).toBeUndefined();
  });
});

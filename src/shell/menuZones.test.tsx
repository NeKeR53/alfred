import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { hoverRow } from "../../tests/support/rows";
import type { ConversationHeader } from "../features/agent/model";
import { invoke } from "../lib/native";
import type { ResolvedPage, Snapshot } from "../lib/types";
import { AppShell } from "./AppShell";
import { agentZoneRows } from "./agentZone";
import { frameContext, handleFrameRequest } from "./frameBridge";
import { entryTarget, type MenuZone, moveEntry, orderedEntries, useMenuZones } from "./menuZones";
import { useShell } from "./store";

vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

vi.mock("../lib/native", () => ({
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
  frameBase: (base: string) => base,
  inTauri: false,
  openPageWindow: vi.fn(async () => undefined),
  notifySystem: vi.fn(async () => false),
  AlfredError: class extends Error {
    constructor({ message }: { message: string }) {
      super(message);
    }
  },
}));

function page(module: string, id: string, title: string, extra: Partial<ResolvedPage> = {}): ResolvedPage {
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
    ...extra,
  };
}

function fixture(): Snapshot {
  return {
    path: "/espace",
    name: "Espace",
    accent: null,
    sections: [
      {
        id: "produits/principal",
        module: "produits",
        label: "Catalogue",
        icon: "box",
        color: null,
        hidden: false,
        pages: [page("produits", "liste", "Produits"), page("produits", "vue", "Vue produit")],
      },
      {
        id: "notes/principal",
        module: "notes",
        label: "Notes",
        icon: "notebook",
        color: null,
        hidden: false,
        pages: [page("notes", "carnet", "Carnet", { hidden: true })],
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

const zone: MenuZone = {
  title: "Produits",
  order: "user",
  visible: 2,
  entries: [
    { id: "atlas", label: "Atlas", status: "ok", page: "vue" },
    {
      id: "borea",
      label: "Boréa",
      status: "error",
      badge: 3,
      actions: [{ id: "rename", label: "Renommer", icon: "pencil" }],
    },
    { id: "cirrus", label: "Cirrus", status: "running" },
  ],
};

const mockedInvoke = vi.mocked(invoke);

beforeEach(() => {
  localStorage.clear();
  useShell.setState({
    snapshot: fixture(),
    view: { kind: "agent" },
    activeTab: {},
    activeEntry: {},
    sidebarCollapsed: false,
  });
  useMenuZones.setState({ zones: { "produits/liste": zone, "notes/carnet": zone } });
  mockedInvoke.mockReset();
  mockedInvoke.mockImplementation(async (command: string) => {
    if (command === "menuZones.list") return useMenuZones.getState().zones;
    if (command === "badges.list") return {};
    return null;
  });
});

describe("ordre et cible d’une entrée", () => {
  it("suit l’ordre de l’utilisateur, les nouvelles entrées à la fin", () => {
    const ordered = orderedEntries({ ...zone, userOrder: ["cirrus", "atlas"] });
    expect(ordered.map((entry) => entry.id)).toEqual(["cirrus", "atlas", "borea"]);
    expect(orderedEntries({ ...zone, order: "page", userOrder: ["cirrus"] }).map((entry) => entry.id)).toEqual([
      "atlas",
      "borea",
      "cirrus",
    ]);
  });

  it("ouvre la page nommée par l’entrée, dans la même copie", () => {
    expect(entryTarget("produits/liste", { id: "a", label: "A" })).toBe("produits/liste");
    expect(entryTarget("produits/liste", { id: "a", label: "A", page: "vue" })).toBe("produits/vue");
    expect(entryTarget("produits/liste@recette", { id: "a", label: "A", page: "vue" })).toBe("produits/vue@recette");
  });

  it("déplace une entrée d’un cran et l’enregistre", () => {
    expect(moveEntry("produits/liste", zone, "atlas", -1)).toBe(false);
    expect(moveEntry("produits/liste", zone, "atlas", 1)).toBe(true);
    expect(useMenuZones.getState().zones["produits/liste"].userOrder).toEqual(["borea", "atlas", "cirrus"]);
    expect(mockedInvoke).toHaveBeenCalledWith("menuZones.reorder", {
      page: "produits/liste",
      order: ["borea", "atlas", "cirrus"],
    });
  });
});

describe("menu.* depuis une page ou une fonction", () => {
  const pageFrame = { kind: "page" as const, module: "produits", reference: "produits/liste" };

  it("vise la zone de la page, ou celle d’une page nommée du module", async () => {
    await handleFrameRequest(pageFrame, "menu.update", { op: "setEntries", entries: [], subject: "falsifié" });
    expect(mockedInvoke).toHaveBeenLastCalledWith("frame.menuZones.update", {
      op: "setEntries",
      entries: [],
      subject: { kind: "page", module: "produits", reference: "produits/liste" },
      page: "produits/liste",
    });
    const fn = { kind: "function" as const, module: "produits", reference: "produits/synchroniser" };
    await expect(handleFrameRequest(fn, "menu.update", { op: "clear" })).rejects.toThrow(/page nommée/);
    await handleFrameRequest(fn, "menu.update", { op: "clear", page: "liste" });
    expect(mockedInvoke).toHaveBeenLastCalledWith(
      "frame.menuZones.update",
      expect.objectContaining({ page: "produits/liste", op: "clear" }),
    );
    await expect(handleFrameRequest(fn, "menu.update", { op: "clear", page: "absente" })).rejects.toThrow(
      /Menu refusé/,
    );
  });

  it("donne l’entrée ouverte dans le contexte de la page et de son panneau", () => {
    expect(frameContext(pageFrame).entry).toBeNull();
    useShell.setState({ activeEntry: { "produits/liste": { id: "atlas", label: "Atlas", zone: "produits/liste" } } });
    expect(frameContext(pageFrame).entry).toEqual({ id: "atlas", label: "Atlas" });
    expect(
      frameContext({ kind: "panel", module: "produits", reference: "produits/detail", host: "produits/liste" }).entry,
    ).toEqual({ id: "atlas", label: "Atlas" });
  });
});

/** Coquille dont la zone Alfred suit l’ordre choisi, comme `useAgentZone`. */
function OrderedShell({ headers }: { headers: ConversationHeader[] }) {
  const order = useShell((state) => state.agentOrder);
  return (
    <AppShell
      agent={<div>Agent</div>}
      settingsTabs={[]}
      agentAvailable
      agentZone={{ rows: agentZoneRows(headers, () => "idle", false, order), onOpen: vi.fn(), onAction: vi.fn() }}
    />
  );
}

describe("zone dans le menu de gauche", () => {
  const renderShell = () => render(<AppShell agent={<div>Agent</div>} settingsTabs={[]} agentAvailable={false} />);
  const navigation = () => screen.getAllByRole("treegrid", { name: "Navigation principale" })[0];
  const row = (name: string) => within(navigation()).getByRole("row", { name });

  it("conversations : une ligne chacune, l’icône d’état en tête comme dans OneApp", async () => {
    const conv = (id: string, title: string, createdAt: number) =>
      ({
        id,
        title,
        provider: "codex",
        createdAt,
        updatedAt: "2026-11-24T08:00:00Z",
        archived: false,
        started: true,
      }) as unknown as ConversationHeader;
    const states: Record<string, "working" | "attention" | "done" | "idle" | "error"> = {
      a: "working",
      b: "attention",
      c: "done",
      d: "idle",
      e: "error",
    };
    const rows = agentZoneRows(
      [
        conv("a", "Au travail", 5),
        conv("b", "Question", 4),
        conv("c", "Finie", 3),
        conv("d", "En veille", 2),
        conv("e", "Échec", 1),
      ],
      (h) => states[h.id],
      false,
    );
    render(
      <AppShell
        agent={<div>Agent</div>}
        settingsTabs={[]}
        agentAvailable
        agentZone={{ rows, onOpen: vi.fn(), onAction: vi.fn() }}
      />,
    );
    const row = async (name: RegExp) => screen.findByRole("row", { name });
    const icon = async (name: RegExp) => (await row(name)).querySelector("[data-state]")?.getAttribute("data-state");
    expect(await icon(/^Au travail/)).toBe("running");
    expect(await icon(/^Question/)).toBe("question");
    expect(await icon(/^Finie/)).toBe("done");
    expect(await icon(/^En veille/)).toBe("idle");
    expect(await icon(/^Échec/)).toBe("error");
    // Une seule ligne : ni harnais ni état en sous-titre, ni points à droite.
    const finished = await row(/^Finie/);
    expect(finished).not.toHaveTextContent("Codex");
    expect(within(finished).queryByRole("img", { name: "Non lu" })).toBeNull();
    expect(finished.querySelector("[data-activity]")).toBeNull();
  });

  it("conversations : les délégués se rangent sous leur coordinatrice, et un clic ouvre le délégué", async () => {
    const user = userEvent.setup();
    const onOpen = vi.fn();
    const conv = (id: string, title: string, createdAt: number, extra: Partial<ConversationHeader> = {}) =>
      ({
        id,
        title,
        provider: "claude",
        createdAt,
        updatedAt: createdAt,
        archived: false,
        started: true,
        ...extra,
      }) as unknown as ConversationHeader;
    const headers = [
      conv("demo", "Préparer la démo", 1),
      conv("vq3", "Ventes Q3", 2, { coordinator: true }),
      conv("d1", "ventes · délégué", 3, { parent: "vq3" }),
      conv("d2", "demandes · délégué", 4, { parent: "vq3" }),
      conv("d3", "documentation · délégué", 5, { parent: "vq3" }),
    ];
    const { unmount } = render(
      <AppShell
        agent={<div>Agent</div>}
        settingsTabs={[]}
        agentAvailable
        agentZone={{ rows: agentZoneRows(headers, () => "idle", false), onOpen, onAction: vi.fn() }}
      />,
    );
    // Au premier niveau, la coordinatrice et la conversation ordinaire seulement.
    const coordinator = await screen.findByRole("row", { name: /^Ventes Q3/ });
    expect(coordinator).toHaveAttribute("aria-level", "2");
    // Comme dans OneApp, repliée tant qu’aucun délégué n’attend de réponse ni n’a échoué : la ligne résumé la remplace.
    expect(screen.queryByRole("row", { name: /^ventes/ })).toBeNull();
    await user.click(screen.getByRole("row", { name: /3 éléments/ }));
    // Dépliée : ses délégués dessous, sans « · délégué », dans l’ordre où elle les a lancés, reliés par le trait ; le
    // dernier finit par le coude (D-042).
    const delegateRows = screen.getAllByRole("row").filter((row) => row.getAttribute("aria-level") === "3");
    expect(delegateRows.map((row) => row.getAttribute("aria-label"))).toEqual(["ventes", "demandes", "documentation"]);
    expect(delegateRows.map((row) => row.querySelectorAll(".border-tree-line").length)).toEqual([2, 2, 1]);
    await user.click(screen.getByRole("row", { name: /^demandes/ }));
    expect(onOpen).toHaveBeenCalledWith("d2");
    unmount();

    // Un délégué qui attend une réponse : la coordinatrice porte le « ? » et s’ouvre dépliée.
    localStorage.clear();
    render(
      <AppShell
        agent={<div>Agent</div>}
        settingsTabs={[]}
        agentAvailable
        agentZone={{
          rows: agentZoneRows(headers, (h) => (h.id === "d3" ? "attention" : "idle"), false),
          onOpen,
          onAction: vi.fn(),
        }}
      />,
    );
    const asking = await screen.findByRole("row", { name: /^Ventes Q3/ });
    expect(asking.querySelector("[data-state]")?.getAttribute("data-state")).toBe("question");
    expect(await screen.findByRole("row", { name: /^documentation/ })).toBeInTheDocument();
    // Repliée par l’utilisateur : son choix l’emporte, la ligne résumé revient.
    await user.click(within(asking).getByRole("button", { name: /^Replier Ventes Q3/, hidden: true }));
    expect(screen.queryByRole("row", { name: /^ventes/ })).toBeNull();
    expect(screen.getByRole("row", { name: /3 éléments/ })).toBeInTheDocument();
  });

  it("conversations : un délégué dont la coordinatrice est archivée reste en haut et dit de qui il est le délégué", async () => {
    const headers = [
      { id: "vq3", title: "Ventes Q3", provider: "claude", createdAt: 1, archived: true, started: true },
      {
        id: "d1",
        title: "ventes · délégué",
        provider: "claude",
        createdAt: 2,
        archived: false,
        started: true,
        parent: "vq3",
      },
    ] as unknown as ConversationHeader[];
    render(
      <AppShell
        agent={<div>Agent</div>}
        settingsTabs={[]}
        agentAvailable
        agentZone={{ rows: agentZoneRows(headers, () => "idle", false), onOpen: vi.fn(), onAction: vi.fn() }}
      />,
    );
    const orphan = await screen.findByRole("row", { name: /^ventes/ });
    expect(orphan).toHaveAttribute("aria-level", "2");
    // Dans l’étiquette grise à droite du titre, comme le produit d’un agent de OneApp.
    expect(orphan).toHaveTextContent("Délégué de Ventes Q3");
    expect(screen.queryByRole("row", { name: /^Ventes Q3/ })).toBeNull();
  });

  it("conversations : le « + » du titre de la section lance une nouvelle conversation", async () => {
    const user = userEvent.setup();
    const onNew = vi.fn();
    const rows = agentZoneRows(
      [
        {
          id: "c1",
          title: "Factures",
          updatedAt: "2026-11-24T08:00:00Z",
          archived: false,
          started: true,
        } as unknown as ConversationHeader,
      ],
      () => "idle",
      false,
    );
    render(
      <AppShell
        agent={<div>Agent</div>}
        settingsTabs={[]}
        agentAvailable
        agentZone={{ rows, onOpen: vi.fn(), onAction: vi.fn(), onNew }}
      />,
    );
    const header = await screen.findByRole("row", { name: /^Alfred/ });
    await user.click(within(hoverRow(header)).getByRole("button", { name: "Nouvelle conversation", hidden: true }));
    expect(onNew).toHaveBeenCalledTimes(1);
  });

  it("conversation : Renommer et Archiver en boutons-icônes au survol, comme dans OneApp, sans menu « … »", async () => {
    const user = userEvent.setup();
    const onAction = vi.fn();
    const rows = agentZoneRows(
      [
        {
          id: "c1",
          title: "Factures",
          updatedAt: "2026-11-24T08:00:00Z",
          archived: false,
          started: true,
          unread: false,
        } as unknown as ConversationHeader,
      ],
      () => "idle",
      false,
    );
    render(
      <AppShell
        agent={<div>Agent</div>}
        settingsTabs={[]}
        agentAvailable
        agentZone={{ rows, onOpen: vi.fn(), onAction }}
      />,
    );
    const conversation = await screen.findByRole("row", { name: /^Factures/ });
    expect(within(conversation).queryByRole("button", { name: /^Actions sur Factures/, hidden: true })).toBeNull();
    await user.click(within(hoverRow(conversation)).getByRole("button", { name: "Archiver Factures", hidden: true }));
    expect(onAction).toHaveBeenCalledWith("c1", "archive");
    await user.click(within(hoverRow(conversation)).getByRole("button", { name: "Renommer Factures", hidden: true }));
    const input = await screen.findByRole("textbox", { name: /Nom/ });
    await user.clear(input);
    await user.type(input, "Factures 2026");
    await user.click(screen.getByRole("button", { name: "Renommer" }));
    expect(onAction).toHaveBeenCalledWith("c1", "rename", "Factures 2026");
  });

  it("conversation : avec « Ouvrir dans une fenêtre », Renommer reste seul avant le « … », qui porte les deux autres", async () => {
    const user = userEvent.setup();
    const onAction = vi.fn();
    const rows = agentZoneRows(
      [{ id: "c1", title: "Factures", createdAt: 1, archived: false, started: true } as unknown as ConversationHeader],
      () => "idle",
    );
    render(
      <AppShell
        agent={<div>Agent</div>}
        settingsTabs={[]}
        agentAvailable
        agentZone={{ rows, onOpen: vi.fn(), onAction }}
      />,
    );
    const conversation = await screen.findByRole("row", { name: /^Factures/ });
    expect(
      within(hoverRow(conversation)).getByRole("button", { name: "Renommer Factures", hidden: true }),
    ).toBeTruthy();
    expect(within(conversation).queryByRole("button", { name: "Archiver Factures", hidden: true })).toBeNull();
    await user.click(within(conversation).getByRole("button", { name: /^Actions sur Factures/, hidden: true }));
    expect(await screen.findByRole("menuitem", { name: /Ouvrir dans une fenêtre/ })).toBeTruthy();
    await user.click(screen.getByRole("menuitem", { name: /Archiver/ }));
    expect(onAction).toHaveBeenCalledWith("c1", "archive");
  });

  it("conversations : « Trier », épinglé au titre, range par activité récente et garde le choix", async () => {
    const user = userEvent.setup();
    useShell.setState({ agentOrder: "created" } as never);
    const headers = [
      { id: "ancienne", title: "Ancienne", createdAt: 1, updatedAt: 9, archived: false, started: true },
      { id: "recente", title: "Récente", createdAt: 2, updatedAt: 3, archived: false, started: true },
    ] as unknown as ConversationHeader[];
    render(<OrderedShell headers={headers} />);
    const labels = () =>
      screen
        .getAllByRole("row")
        .filter((row) => row.getAttribute("aria-level") === "2")
        .map((row) => row.getAttribute("aria-label"));
    await screen.findByRole("row", { name: /^Récente/ });
    expect(labels()).toEqual(["Récente", "Ancienne"]);
    // Toujours visible, sans survol (D-625).
    const header = screen.getByRole("row", { name: /^Alfred/ });
    await user.click(within(header).getByRole("button", { name: "Trier les conversations", hidden: true }));
    await user.click(await screen.findByRole("menuitemradio", { name: "Par activité récente" }));
    await waitFor(() => expect(labels()).toEqual(["Ancienne", "Récente"]));
    expect(useShell.getState().agentOrder).toBe("activity");
    expect(invoke).toHaveBeenCalledWith("settings.set", { key: "shell.agentOrder", value: "activity" });
  });

  it("range les entrées en sous-pages de la section, et ouvre la page avec l’entrée", async () => {
    const user = userEvent.setup();
    renderShell();
    await user.click(within(row("Catalogue")).getByRole("button", { name: /^Déplier/ }));
    // Toutes les entrées de la zone, avec leur compteur ; une page masquée masque sa zone.
    expect(row("Atlas")).toBeTruthy();
    expect(row("Boréa")).toHaveTextContent("3");
    expect(row("Cirrus")).toBeTruthy();
    expect(within(navigation()).getAllByRole("row", { name: "Atlas" })).toHaveLength(1);

    await user.click(row("Atlas"));
    const state = useShell.getState();
    expect(state.view).toEqual({ kind: "section", id: "produits/principal" });
    expect(state.activeTab["produits/principal"]).toBe("produits/vue");
    expect(state.activeEntry["produits/vue"]).toEqual({ id: "atlas", label: "Atlas", zone: "produits/liste" });
    await waitFor(() => expect(row("Atlas")).toHaveAttribute("aria-selected", "true"));

    // L’entrée de la section rouvre ses pages sans entrée.
    await user.click(row("Catalogue"));
    expect(useShell.getState().activeEntry["produits/vue"]).toBeUndefined();
  });

  it("renomme une entrée par son action, et la page reçoit le nouveau libellé", async () => {
    const user = userEvent.setup();
    renderShell();
    await user.click(within(row("Catalogue")).getByRole("button", { name: /^Déplier/ }));
    await user.click(within(hoverRow(row("Boréa"))).getByRole("button", { name: "Renommer Boréa" }));
    const input = await screen.findByRole("textbox", { name: /Nom/ });
    await user.clear(input);
    await user.type(input, "Boréa 2");
    await user.click(screen.getByRole("button", { name: "Renommer" }));
    await waitFor(async () => {
      const actions = await handleFrameRequest(
        { kind: "page", module: "produits", reference: "produits/liste" },
        "menu.takeActions",
        {},
      );
      expect(actions).toEqual([{ entry: "borea", action: "rename", value: "Boréa 2" }]);
    });
  });
});

describe("zone de la page Agent", () => {
  const header = (id: string, createdAt: number, extra: Partial<ConversationHeader> = {}) =>
    ({
      id,
      title: id,
      provider: "codex",
      createdAt,
      updatedAt: createdAt,
      archived: false,
      started: true,
      unread: false,
      ...extra,
    }) as unknown as ConversationHeader;

  it("la plus récemment créée d’abord, quel que soit son état, sans les archivées", () => {
    const states = { a: "idle", b: "error", c: "attention", d: "working" } as const;
    const rows = agentZoneRows(
      [header("a", 4), header("b", 1), header("c", 2), header("d", 3), header("e", 5, { archived: true })],
      (h) => states[h.id as keyof typeof states],
    );
    expect(rows.map((row) => [row.id, row.state])).toEqual([
      ["a", "idle"],
      ["d", "running"],
      ["c", "question"],
      ["b", "error"],
    ]);
    expect(rows[0].actions?.map((action) => action.id)).toEqual(["rename", "window", "archive"]);
    expect(agentZoneRows([header("a", 1)], () => "idle", false)[0].actions?.map((a) => a.id)).toEqual([
      "rename",
      "archive",
    ]);
  });
});

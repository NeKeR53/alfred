import { beforeEach, describe, expect, it, vi } from "vitest";

vi.hoisted(() => {
  // jsdom n’a pas `matchMedia`, que le magasin de la coque lit à sa création.
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: vi.fn(async () => null),
  onNativeEvent: vi.fn(() => () => undefined),
}));

type Module = typeof import("./agentsWindow");
type Store = typeof import("./store");
type Message = { name: string; payload: unknown };

/** Deux bouts reliés : ce que l’un envoie, l’autre le reçoit, dans l’ordre et après coup. */
function pair() {
  const handlers: Array<Set<(message: Message) => void>> = [new Set(), new Set()];
  const end = (mine: number) => ({
    send: (name: string, payload: unknown) =>
      queueMicrotask(() => {
        for (const handler of handlers[1 - mine]) handler({ name, payload: structuredClone(payload) });
      }),
    listen: (handler: (message: Message) => void) => {
      handlers[mine].add(handler);
      return () => handlers[mine].delete(handler);
    },
  });
  return [end(0), end(1)] as const;
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 120));

/** Deux fenêtres : chacune a ses propres modules, donc son propre magasin. */
async function windows() {
  vi.resetModules();
  const main = { window: (await import("./agentsWindow")) as Module, store: (await import("./store")) as Store };
  vi.resetModules();
  const detached = { window: (await import("./agentsWindow")) as Module, store: (await import("./store")) as Store };
  return { main, detached };
}

describe("fenêtre Agent détachée", () => {
  beforeEach(() => vi.useRealTimers());

  it("affiche les conversations de la principale et lui transmet les actions, sans changer sa conversation ouverte", async () => {
    const { main, detached } = await windows();
    expect(main.store.useAgents).not.toBe(detached.store.useAgents);
    const [mainEnd, detachedEnd] = pair();
    main.store.useAgents.setState({ ready: true });
    const first = main.store.useAgents.getState().create({ title: "Préparer la recette" });
    await main.store.useAgents.getState().open(first.id);
    const sent: unknown[][] = [];
    main.store.useAgents.setState({
      send: async (...args: unknown[]) => {
        sent.push(args);
      },
    } as never);
    const stopServing = await main.window.serveAgentsWindow(mainEnd);
    detached.window.mirrorAgents(detachedEnd);
    await flush();

    // L’état arrive dans le miroir ; la conversation ouverte de la principale ne le suit pas.
    const mirror = detached.store.useAgents;
    expect(mirror.getState().headers.map((header) => header.title)).toEqual(["Préparer la recette"]);
    expect(mirror.getState().activeId).toBeNull();

    // Une conversation créée dans la fenêtre détachée existe aussitôt chez elle, puis dans la principale.
    const second = mirror.getState().create({ title: "Liste de courses" });
    expect(mirror.getState().loaded[second.id]).toBeDefined();
    await mirror.getState().open(second.id);
    await flush();
    expect(main.store.useAgents.getState().loaded[second.id]?.title).toBe("Liste de courses");
    expect(main.store.useAgents.getState().activeId).toBe(first.id);
    expect(mirror.getState().activeId).toBe(second.id);

    // Un message part par la principale, propriétaire de la session.
    await mirror.getState().send(second.id, { text: "Bonjour", attachments: [], contexts: [] });
    expect(sent).toEqual([[second.id, { text: "Bonjour", attachments: [], contexts: [] }]]);

    // Un renommage dans la principale se voit dans le miroir.
    main.store.useAgents.getState().update(first.id, { title: "Recette du dimanche" });
    await flush();
    expect(mirror.getState().headers.find((header) => header.id === first.id)?.title).toBe("Recette du dimanche");

    // Une action refusée par la principale rejette dans la fenêtre détachée.
    main.store.useAgents.setState({
      cancel: async () => {
        throw new Error("Rien à arrêter.");
      },
    } as never);
    await expect(mirror.getState().cancel(second.id)).rejects.toThrow("Rien à arrêter.");
    stopServing();
  });

  it("fenêtre de page : affiche, envoie et renomme, mais seule la principale écrit la conversation", async () => {
    const { invoke } = await import("../../lib/native");
    const calls = vi.mocked(invoke);
    const { main, detached } = await windows();
    const [mainEnd, pageEnd] = pair();
    main.store.useAgents.setState({ ready: true });
    const stopServing = await main.window.serveAgentsWindow(mainEnd);
    detached.window.mirrorAgents(pageEnd, true);
    const mirror = detached.store.useAgents;
    const owner = main.store.useAgents;
    await flush();
    // Sans conversation affichée, la fenêtre de page ne demande rien.
    expect(mirror.getState().ready).toBe(false);
    await mirror.getState().load();
    expect(mirror.getState().ready).toBe(true);

    calls.mockClear();
    const { id } = mirror
      .getState()
      .create({ title: "Question", origin: { reference: "a/b", title: "A", agent: true } });
    mirror.getState().update(id, { title: "Question 2" });
    await flush();
    expect(owner.getState().loaded[id]).toMatchObject({ title: "Question 2", origin: { reference: "a/b" } });
    expect(mirror.getState().loaded[id].title).toBe("Question 2");

    // L’enregistrement différé a le temps de partir dans les deux fenêtres : il n’y en a qu’un.
    await new Promise((resolve) => setTimeout(resolve, 1700));
    const saves = calls.mock.calls.filter(
      ([command, args]) =>
        command === "conversations.save" && (args as { conversation: { id: string } }).conversation.id === id,
    );
    expect(saves).toHaveLength(1);
    calls.mockClear();
    stopServing();
    // La principale n’écoute plus : la fenêtre de page n’écrit ni n’ouvre de session d’elle-même.
    void mirror.getState().rename(id, "Autre");
    void mirror.getState().send(id, { text: "Bonjour", attachments: [], contexts: [] });
    mirror.getState().update(id, { title: "Autre" });
    await new Promise((resolve) => setTimeout(resolve, 1700));
    expect(calls.mock.calls).toEqual([]);
  }, 10_000);

  it("une publication partie avant une création ne l’efface pas de la fenêtre qui l’a faite", async () => {
    const { detached } = await windows();
    let receive: (message: Message) => void = () => undefined;
    const transport = {
      send: () => undefined,
      listen: (handler: typeof receive) => {
        receive = handler;
        return () => undefined;
      },
    };
    detached.window.mirrorAgents(transport, true);
    await flush();
    const { id } = detached.store.useAgents.getState().create();
    const patch = { shared: { headers: [], ready: true }, loaded: {}, removed: [], full: true };
    receive({ name: "agents-window:state", payload: patch });
    const state = detached.store.useAgents.getState();
    expect(state.headers.map((header) => header.id)).toEqual([id]);
    expect(state.loaded[id]).toBeDefined();
  });

  it("attend dans la principale la fin d’un tour lancé par une fenêtre de page", async () => {
    const { main, detached } = await windows();
    const [mainEnd, pageEnd] = pair();
    main.store.useAgents.setState({ ready: true });
    const stopServing = await main.window.serveAgentsWindow(mainEnd);
    detached.window.mirrorAgents(pageEnd, true);
    const { id } = detached.store.useAgents.getState().create();
    const done = detached.store.waitForTurn(id);
    await flush();
    const turn = {
      id: "t",
      user: { text: "a", attachments: [], contexts: [] },
      items: [],
      status: "running",
      startedAt: 1,
    };
    const state = main.store.useAgents.getState();
    main.store.useAgents.setState({ loaded: { [id]: { ...state.loaded[id], turns: [turn] } } } as never);
    await state.cancel(id);
    expect((await done).status).toBe("cancelled");
    stopServing();
  });

  it("les brouillons d’une fenêtre de page s’enregistrent par la principale, avec les siens", async () => {
    vi.resetModules();
    const { invoke } = await import("../../lib/native");
    const calls = vi.mocked(invoke);
    const mainWindow = (await import("./agentsWindow")) as Module;
    const mainDrafts = await import("./drafts");
    await mainDrafts.useComposerDrafts.getState().load();
    vi.resetModules();
    const pageWindow = (await import("./agentsWindow")) as Module;
    const pageDrafts = await import("./drafts");
    const [mainEnd, pageEnd] = pair();
    const stopServing = await mainWindow.serveAgentsWindow(mainEnd);
    pageWindow.mirrorAgents(pageEnd, true);
    await pageDrafts.useComposerDrafts.getState().load();
    calls.mockClear();
    mainDrafts.useComposerDrafts.getState().patch("principale", { text: "ici" });
    pageDrafts.useComposerDrafts.getState().patch("page", { text: "là" });
    await pageDrafts.flushComposerDrafts();
    await mainDrafts.flushComposerDrafts();
    const writes = calls.mock.calls.filter(([command]) => command === "settings.set");
    expect(writes.length).toBeGreaterThan(0);
    for (const [, args] of writes)
      expect(Object.keys((args as { value: object }).value)).toEqual(["principale", "page"]);
    stopServing();
  });

  it("dit que la principale ne répond pas, n’agit pas à sa place, et se rétablit quand elle démarre", async () => {
    const { detached } = await windows();
    let receive: (message: Message) => void = () => undefined;
    const sent: string[] = [];
    let reachable = false;
    const transport = {
      send: (name: string) => {
        sent.push(name);
        return reachable;
      },
      listen: (handler: typeof receive) => {
        receive = handler;
        return () => undefined;
      },
    };
    detached.window.mirrorAgents(transport, true);
    const mirror = detached.store.useAgents;
    await mirror.getState().load();
    expect(mirror.getState().loadError).toMatch(/ne répond pas/);
    await expect(mirror.getState().rename("a", "b")).rejects.toThrow(/ne répond pas/);

    reachable = true;
    sent.length = 0;
    receive({ name: "agents-window:ready", payload: null });
    await flush();
    expect(sent).toContain("agents-window:hello");
    // JSON ne transporte pas `undefined` : l’erreur s’efface par `cleared`.
    const patch = { shared: { headers: [], ready: true }, loaded: {}, removed: [], cleared: ["loadError"], full: true };
    receive({ name: "agents-window:state", payload: patch });
    expect(mirror.getState()).toMatchObject({ ready: true, loadError: undefined });
  });

  it("ne publie que ce qui a changé", async () => {
    const { main } = await windows();
    const state = main.store.useAgents.getState();
    const conversation = state.create({ title: "A" });
    const before = main.store.useAgents.getState();
    const full = main.window.diffState(before, undefined);
    expect(full.full).toBe(true);
    main.store.useAgents.getState().update(conversation.id, { title: "B" });
    const after = main.store.useAgents.getState();
    const patch = main.window.diffState(after, before);
    expect(Object.keys(patch.loaded)).toEqual([conversation.id]);
    expect(Object.keys(patch.shared)).toContain("headers");
    expect(patch.shared).not.toHaveProperty("defaults");
    const applied = main.window.applyPatch(before, { shared: {}, loaded: {}, removed: [conversation.id] });
    expect(applied.loaded).toEqual({});
  });
});

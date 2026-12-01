import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke, onNativeEvent } from "../../lib/native";
import { useNotifications } from "../../shell/notifications";
import type { Marketplace, ModuleUpdate } from "./api";
import { BATCH_MS, type ModuleOverview, newShareFailures, resetModules, startModules, useModules } from "./store";
import { useModuleUpdates } from "./useModuleUpdates";

vi.mock("../../lib/native", () => ({ invoke: vi.fn(), onNativeEvent: vi.fn() }));

const handlers = new Map<string, Array<(payload: unknown) => void>>();
const emit = (name: string) => {
  for (const handler of handlers.get(name) ?? []) handler(null);
};

function overview(id: string, more: Partial<ModuleOverview> = {}): ModuleOverview {
  return {
    module: id,
    name: id.toUpperCase(),
    version: "1.0.0",
    description: "",
    readOnly: false,
    hidden: false,
    origin: { kind: "local", name: null, pinned: false, edited: false },
    setup: { ready: true, left: 0, total: 0 },
    update: null,
    publications: [],
    share: null,
    status: { label: "Actif", tone: "success" },
    ...more,
  };
}

const update = (module: string, more: Partial<ModuleUpdate> = {}) =>
  ({
    module,
    name: module,
    current: "1.0.0",
    available: "1.1.0",
    pinned: false,
    blocked: null,
    ...more,
  }) as ModuleUpdate;

let backend: { modules: ModuleOverview[]; updates: ModuleUpdate[]; marketplaces: Marketplace[] };
const calls = (command: string, refresh?: boolean) =>
  vi
    .mocked(invoke)
    .mock.calls.filter(([name, args]) => name === command && (refresh === undefined || args?.refresh === refresh))
    .length;

beforeEach(() => {
  resetModules();
  handlers.clear();
  useNotifications.setState({ items: [] } as never);
  backend = { modules: [overview("crm")], updates: [update("crm")], marketplaces: [] };
  vi.mocked(onNativeEvent).mockImplementation((name, handler) => {
    handlers.set(name, [...(handlers.get(name) ?? []), handler]);
    return () =>
      handlers.set(
        name,
        (handlers.get(name) ?? []).filter((item) => item !== handler),
      );
  });
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === "modules.overview") return { modules: backend.modules };
    if (command === "marketplace.updates") return backend.updates;
    if (command === "marketplace.publications") return [];
    if (command === "marketplace.list") return backend.marketplaces;
    if (command === "clients.list") return { clients: [], needs: [], redirectUri: null };
    if (command === "vault.list") return [];
    if (command === "python.envs") return { uv: true, envs: [] };
    throw new Error(`commande inattendue : ${command}`);
  });
  vi.useFakeTimers();
});

afterEach(() => {
  resetModules();
  vi.useRealTimers();
});

describe("couche de données des modules", () => {
  it("vérifie le réseau une seule fois à l’ouverture, puis toutes les 30 minutes, quel que soit le nombre d’utilisateurs", async () => {
    const stops = [startModules(), startModules()];
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(calls("marketplace.updates", true)).toBe(1);
    expect(useModules.getState().overview?.map((module) => module.module)).toEqual(["crm"]);

    await act(() => vi.advanceTimersByTimeAsync(30 * 60 * 1000));
    expect(calls("marketplace.updates", true)).toBe(2);

    for (const stop of stops) stop();
    await act(() => vi.advanceTimersByTimeAsync(60 * 60 * 1000));
    expect(calls("marketplace.updates", true)).toBe(2);
  });

  it("regroupe une rafale d’événements en une seule relecture, après 250 ms", async () => {
    const stop = startModules();
    await act(() => vi.advanceTimersByTimeAsync(0));
    const before = calls("modules.overview");

    emit("space:changed");
    emit("clients:changed");
    emit("teamSync:changed");
    await act(() => vi.advanceTimersByTimeAsync(BATCH_MS - 1));
    expect(calls("modules.overview")).toBe(before);
    await act(() => vi.advanceTimersByTimeAsync(1));
    expect(calls("modules.overview")).toBe(before + 1);
    expect(calls("marketplace.updates", true)).toBe(1);
    stop();
  });

  it("garde les données et dit l’erreur quand une relecture échoue", async () => {
    await act(() => useModules.getState().reload());
    vi.mocked(invoke).mockRejectedValueOnce(new Error("disque plein"));
    await act(() => useModules.getState().reload());
    const state = useModules.getState();
    expect(state.overview).toHaveLength(1);
    expect(state.error).toBe("disque plein");
    expect(state.updatedAt).toBeDefined();
  });

  it("notifie un partage en équipe qui passe en échec, une seule fois", async () => {
    const shared = (lastError: string | null) =>
      overview("carnet", {
        share: { linked: true, url: "git@x", lastSync: null, lastError, problems: [] },
      });
    backend.modules = [shared(null)];
    await act(() => useModules.getState().reload());
    backend.modules = [shared("dossier hors ligne")];
    await act(() => useModules.getState().reload());
    await act(() => useModules.getState().reload());
    const items = useNotifications.getState().items.filter((item) => item.title === "Partage de CARNET en échec");
    expect(items).toHaveLength(1);
    expect(items[0]?.description).toBe("dossier hors ligne");
  });

  it("ne notifie pas les échecs déjà là à la première lecture", () => {
    const failing = overview("carnet", {
      share: { linked: true, url: "git@x", lastSync: null, lastError: "hors ligne", problems: [] },
    });
    expect(newShareFailures(undefined, [failing])).toEqual([]);
    expect(newShareFailures([overview("carnet")], [failing])).toEqual([failing]);
  });

  it("compte les mises à jour applicables, sans les modules figés ni bloqués", async () => {
    backend.updates = [update("a"), update("b", { pinned: true }), update("c", { blocked: "v2 refusée" })];
    const { result, unmount } = renderHook(() => useModuleUpdates());
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(result.current).toBe(1);
    unmount();
  });
});

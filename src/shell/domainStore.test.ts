import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const native = vi.hoisted(() => ({ listeners: new Map<string, Set<(payload: unknown) => void>>() }));
vi.mock("../lib/native", () => ({
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    const set = native.listeners.get(name) ?? new Set();
    set.add(handler);
    native.listeners.set(name, set);
    return () => set.delete(handler);
  },
  invoke: vi.fn(),
}));

import type { Snapshot } from "../lib/types";
import { createDomainStore, GROUP_DELAY } from "./domainStore";
import { useShell } from "./store";

const emit = (name: string, payload: unknown = null) => {
  for (const handler of native.listeners.get(name) ?? []) handler(payload);
};
const openSpace = (path: string) => useShell.setState({ snapshot: { path } as Snapshot });

beforeEach(() => {
  vi.useFakeTimers();
  native.listeners.clear();
  openSpace("/espace");
});
afterEach(() => vi.useRealTimers());

describe("store d’un domaine", () => {
  it("lit au premier abonné, puis une seule fois par rafale d’événements", async () => {
    let reads = 0;
    const store = createDomainStore({ name: "test", read: async () => ++reads, events: ["a:changed", "b:changed"] });
    const release = store.retain();
    const second = store.retain();
    await vi.advanceTimersByTimeAsync(0);
    expect(reads).toBe(1);
    expect(store.useStore.getState().data).toBe(1);

    emit("a:changed");
    emit("b:changed");
    await vi.advanceTimersByTimeAsync(GROUP_DELAY - 10);
    emit("a:changed");
    await vi.advanceTimersByTimeAsync(GROUP_DELAY - 10);
    expect(reads).toBe(1);
    await vi.advanceTimersByTimeAsync(20);
    expect(reads).toBe(2);

    release();
    second();
    emit("a:changed");
    await vi.advanceTimersByTimeAsync(GROUP_DELAY * 2);
    expect(reads).toBe(2);
  });

  it("garde seulement les événements acceptés", async () => {
    let reads = 0;
    const store = createDomainStore({
      name: "module",
      read: async () => ++reads,
      events: ["teamSync:changed"],
      accept: (_, payload) => (payload as { module?: string }).module === "crm",
    });
    const release = store.retain();
    await vi.advanceTimersByTimeAsync(0);
    emit("teamSync:changed", { module: "notes" });
    await vi.advanceTimersByTimeAsync(GROUP_DELAY);
    expect(reads).toBe(1);
    emit("teamSync:changed", { module: "crm" });
    await vi.advanceTimersByTimeAsync(GROUP_DELAY);
    expect(reads).toBe(2);
    release();
  });

  it("revient en arrière après une action échouée, sauf si une lecture a remplacé la valeur", async () => {
    let value = ["a"];
    const store = createDomainStore({ name: "patch", read: async () => value, events: ["x"] });
    const release = store.retain();
    await vi.advanceTimersByTimeAsync(0);

    const rollback = store.patch((data) => [...data, "b"]);
    expect(store.useStore.getState().data).toEqual(["a", "b"]);
    rollback();
    expect(store.useStore.getState().data).toEqual(["a"]);

    const late = store.patch((data) => [...data, "c"]);
    value = ["a", "c", "d"];
    emit("x");
    await vi.advanceTimersByTimeAsync(GROUP_DELAY);
    late();
    expect(store.useStore.getState().data).toEqual(["a", "c", "d"]);
    release();
  });

  it("garde la valeur précédente quand une lecture échoue, et oublie tout dans un autre espace", async () => {
    let fail = false;
    let reads = 0;
    const store = createDomainStore({
      name: "erreur",
      read: async () => {
        reads += 1;
        if (fail) throw new Error("cœur indisponible");
        return reads;
      },
      events: ["x"],
    });
    const release = store.retain();
    await vi.advanceTimersByTimeAsync(0);
    fail = true;
    await store.refresh();
    expect(store.useStore.getState()).toMatchObject({ data: 1, error: "cœur indisponible", refreshing: false });

    fail = false;
    openSpace("/autre");
    expect(store.useStore.getState().data).toBeUndefined();
    await vi.advanceTimersByTimeAsync(0);
    expect(store.useStore.getState()).toMatchObject({ data: 3, error: undefined });
    release();
  });

  it("prévient après chaque lecture, avec la valeur d’avant", async () => {
    const seen: Array<[number, number | undefined]> = [];
    let n = 0;
    const store = createDomainStore({
      name: "suivi",
      read: async () => ++n,
      events: ["x"],
      onRead: (next, previous) => seen.push([next, previous]),
    });
    const release = store.retain();
    await vi.advanceTimersByTimeAsync(0);
    emit("x");
    await vi.advanceTimersByTimeAsync(GROUP_DELAY);
    expect(seen).toEqual([
      [1, undefined],
      [2, 1],
    ]);
    release();
  });
});

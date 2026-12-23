/**
 * Nouvelles du cœur reçues par toutes les fenêtres (`module:notify`, `jobs:finished`) : la surimpression dans la fenêtre
 * regardée, une seule ligne dans la cloche et une seule notification du système, par la fenêtre principale.
 */
import { render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  handlers: new Map<string, (payload: unknown) => void>(),
  notifySystem: vi.fn(async () => true),
}));
vi.mock("../lib/native", async (original) => ({
  ...(await original<typeof import("../lib/native")>()),
  invoke: vi.fn(async () => null),
  notifySystem: mocks.notifySystem,
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    mocks.handlers.set(name, handler);
    return () => undefined;
  },
}));
window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;

type Page = { __ALFRED_PAGE_WINDOW__?: { reference: string } };

const { ShellServices } = await import("./services");
const { useNotifications } = await import("./notifications");

/** La fenêtre principale, ou une fenêtre de page. Rend le compte des lignes de la cloche et des surimpressions. */
function open(page: boolean) {
  if (page) (window as Page).__ALFRED_PAGE_WINDOW__ = { reference: "notes/liste" };
  render(<ShellServices />);
  return () => [useNotifications.getState().items.length, useNotifications.getState().toasts.length];
}

beforeEach(() => {
  mocks.notifySystem.mockClear();
  useNotifications.getState().clear();
});
afterEach(() => {
  vi.restoreAllMocks();
  delete (window as Page).__ALFRED_PAGE_WINDOW__;
});

const news = { module: "notes", title: "Sauvegarde faite" };

for (const [name, payload, system] of [
  ["module:notify", news, 1],
  ["jobs:finished", { ...news, status: "done" }, 0],
] as const) {
  it(`${name} : regardée, la fenêtre principale montre la nouvelle ; ailleurs, la cloche seule`, () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
    const shown = open(false);
    mocks.handlers.get(name)!(payload);
    expect(shown()).toEqual([1, 1]);
    focus.mockReturnValue(false);
    mocks.handlers.get(name)!(payload);
    expect(shown()).toEqual([2, 1]);
    expect(mocks.notifySystem).toHaveBeenCalledTimes(2 * system);
  });

  it(`${name} : une fenêtre de page ne la répète pas`, () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    const shown = open(true);
    mocks.handlers.get(name)!(payload);
    expect(shown()).toEqual([0, 0]);
    focus.mockReturnValue(true);
    mocks.handlers.get(name)!(payload);
    expect(shown()).toEqual([1, 1]);
    expect(mocks.notifySystem).not.toHaveBeenCalled();
  });
}

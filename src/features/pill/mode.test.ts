/**
 * La pastille et le calque suivent le mode clair ou sombre en direct : celui du système, et le choix des Réglages.
 */
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MODE_CACHE_KEY, useShell } from "../../shell/store";
import { followMode, MODE_KEY } from "./mode";

let dark = false;
const listeners = new Set<() => void>();
const system = (next: boolean) => {
  dark = next;
  for (const changed of listeners) changed();
};
const shown = () => document.documentElement.dataset.theme;
/** Le choix fait dans la fenêtre principale, puis l’annonce de la vue web aux autres fenêtres. */
const choose = (theme: "light" | "dark" | null) => {
  useShell.getState().setTheme(theme);
  // Même page dans l’essai : seule l’annonce doit poser le mode ici.
  document.documentElement.dataset.theme = "ancien";
  window.dispatchEvent(new StorageEvent("storage", { key: MODE_KEY }));
};

let stop: () => void;
beforeEach(() => {
  dark = false;
  localStorage.clear();
  vi.spyOn(window, "matchMedia").mockImplementation(
    () =>
      ({
        get matches() {
          return dark;
        },
        addEventListener: (_name: string, changed: () => void) => listeners.add(changed),
        removeEventListener: (_name: string, changed: () => void) => listeners.delete(changed),
      }) as unknown as MediaQueryList,
  );
  stop = followMode();
});
afterEach(() => {
  stop();
  vi.restoreAllMocks();
  useShell.setState(useShell.getInitialState(), true);
});

it("suit le système en direct, tant qu’aucun mode n’est choisi", () => {
  expect(shown()).toBe("light");
  system(true);
  expect(shown()).toBe("dark");
  system(false);
  expect(shown()).toBe("light");
});

it("prend le mode choisi dans les Réglages, puis revient à celui du système", () => {
  expect(MODE_KEY).toBe(MODE_CACHE_KEY);
  choose("dark");
  expect(shown()).toBe("dark");
  system(true);
  system(false);
  expect(shown()).toBe("dark");
  choose("light");
  system(true);
  expect(shown()).toBe("light");
  choose(null);
  expect(shown()).toBe("dark");
});

it("s’ouvre dans le mode déjà choisi", () => {
  stop();
  localStorage.setItem(MODE_KEY, "dark");
  stop = followMode();
  expect(shown()).toBe("dark");
  stop();
  expect(listeners.size).toBe(0);
});

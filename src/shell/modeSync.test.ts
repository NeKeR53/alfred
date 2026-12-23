/** Une fenêtre détachée (agents, page) suit en direct le mode clair ou sombre choisi dans une autre fenêtre. */
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FakeBackend } from "../../tests/support/fakeBackend";
import { useShell } from "./store";

/** Le système, puis ses changements. */
let dark = false;
const listeners = new Set<() => void>();
const system = (next: boolean) => {
  dark = next;
  for (const changed of listeners) changed();
};
const shown = () => [useShell.getState().theme, document.documentElement.dataset.theme];

/** L’autre fenêtre garde son choix dans la vue web partagée, qui l’annonce ici. */
const chosenElsewhere = (theme: "light" | "dark" | null) => {
  if (theme) localStorage.setItem("alfred.mode", theme);
  else localStorage.removeItem("alfred.mode");
  window.dispatchEvent(new StorageEvent("storage", { key: "alfred.mode", newValue: theme }));
};

const page = window as { __ALFRED_AGENTS_WINDOW__?: unknown };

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
});
afterEach(() => {
  delete page.__ALFRED_AGENTS_WINDOW__;
  listeners.clear();
  vi.restoreAllMocks();
  useShell.setState(useShell.getInitialState(), true);
});

it("la fenêtre détachée prend le mode choisi ailleurs, puis revient à celui du système", async () => {
  page.__ALFRED_AGENTS_WINDOW__ = true;
  const backend = new FakeBackend().install().withSpace("/maison", "Maison", []);
  await useShell.getState().start();
  expect(useShell.getState().startupError).toBeNull();
  await vi.waitFor(() => expect(shown()).toEqual(["light", "light"]));

  chosenElsewhere("dark");
  expect(shown()).toEqual(["dark", "dark"]);
  // Un mode choisi passe avant celui du système.
  system(true);
  system(false);
  expect(shown()).toEqual(["dark", "dark"]);

  chosenElsewhere("light");
  system(true);
  expect(shown()).toEqual(["light", "light"]);

  chosenElsewhere(null);
  expect(shown()).toEqual(["dark", "dark"]);
  system(false);
  expect(shown()).toEqual(["light", "light"]);
  // La fenêtre qui a choisi garde la préférence ; celle-ci ne la réécrit pas.
  expect(backend.calls.filter((call) => call.command === "settings.set")).toEqual([]);
});

it("un démarrage en échec suit quand même le système", async () => {
  page.__ALFRED_AGENTS_WINDOW__ = true;
  const backend = new FakeBackend().install();
  backend.handlers["space.snapshot"] = () => {
    throw new Error("Disque illisible");
  };
  await useShell.getState().start();
  expect(useShell.getState().startupError).toBe("Disque illisible");
  system(true);
  expect(shown()).toEqual(["dark", "dark"]);
});

/**
 * La pastille et le calque suivent la couleur choisie dans la fenêtre principale, sans redémarrage (demande
 * d’Alexandre du 2026-12-22). Chaque fenêtre a sa page : l’événement `storage` est celui que la vue web envoie aux
 * autres fenêtres de même origine.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { AppInfo, Snapshot } from "../../lib/types";
import { accentColor } from "../../runtime/accent";
import { START_CACHE_KEY, useShell } from "../../shell/store";
import { START_KEY, useSpaceAccent } from "./accent";

// biome-ignore lint/plugin: SocleProvider attend l’accent en hexadécimal (D-012).
const free = "#aa3355";
const renders = vi.fn();
function Probe() {
  const accent = useSpaceAccent();
  renders();
  return <output>{accent ?? "thème"}</output>;
}

/** Ce que la fenêtre principale garde, puis l’annonce de la vue web aux autres fenêtres. */
const announce = (key: string | null = START_KEY) =>
  act(() => void window.dispatchEvent(new StorageEvent("storage", { key })));
const open = (path: string, accent: string | null) =>
  act(() =>
    useShell.setState({
      info: {} as AppInfo,
      snapshot: { path, name: path, accent, modules: [] } as unknown as Snapshot,
    }),
  );
const shown = () => screen.getByRole("status").textContent;

afterEach(() => {
  cleanup();
  useShell.setState(useShell.getInitialState(), true);
});

it("la pastille prend la nouvelle couleur dès que la fenêtre principale la garde", () => {
  expect(START_KEY).toBe(START_CACHE_KEY);
  open("/maison", "teal");
  render(<Probe />);
  expect(shown()).toBe(accentColor("teal"));

  // Couleur changée dans Alfred : la coquille garde l’espace relu, sans attendre un redémarrage.
  open("/maison", "violet");
  announce();
  expect(shown()).toBe(accentColor("violet"));

  // Une couleur libre, un autre espace sans couleur, puis l’espace fermé.
  open("/maison", free);
  announce();
  expect(shown()).toBe(free);
  open("/travail", null);
  announce();
  expect(shown()).toBe("thème");
  open("/travail", "green");
  announce();
  expect(shown()).toBe(accentColor("green"));
  act(() => useShell.setState({ snapshot: null }));
  announce();
  expect(shown()).toBe("thème");
});

it("l’espace gardé change sans sa couleur : rien ne se redessine", () => {
  open("/maison", "teal");
  render(<Probe />);
  renders.mockClear();
  open("/maison-renommée", "teal");
  announce();
  announce("alfred.appearance");
  expect(renders).not.toHaveBeenCalled();
});

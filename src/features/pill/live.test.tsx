/**
 * Conversation vocale continue dans la pastille (AP-12) : le cœur tient l’écoute, la fin des phrases et la voix ; la
 * fenêtre montre l’étape (écoute avec le flux du micro, réflexion avec ce qui a été entendu, voix avec ce qui est dit)
 * et offre « Terminer » partout, « Arrêter la voix » pendant la voix. Échap ferme, ce qui finit la conversation côté
 * cœur. Un cœur qui ne répond jamais ne fige rien.
 */
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  const handlers = new Map<string, Array<(payload: unknown) => void>>();
  return {
    handlers,
    emit(name: string, payload: unknown) {
      for (const handler of handlers.get(name) ?? []) handler(payload);
    },
  };
});

vi.mock("../../lib/native", () => ({
  inTauri: false,
  invoke: vi.fn(),
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    native.handlers.set(name, [...(native.handlers.get(name) ?? []), handler]);
    return () =>
      native.handlers.set(
        name,
        (native.handlers.get(name) ?? []).filter((one) => one !== handler),
      );
  },
}));

import { invoke } from "../../lib/native";
import { CLOSED_VIEW, type LiveStage, type PillView } from "./api";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";

let calls: string[];
/** Le cœur ne répond jamais. */
let hang: boolean;
/** `pill.live.stop` échoue. */
let broken: boolean;

beforeEach(() => {
  native.handlers.clear();
  usePill.setState({ view: CLOSED_VIEW, error: null, levels: [], transcript: "", selected: null, speaking: false });
  calls = [];
  hang = false;
  broken = false;
  vi.mocked(invoke).mockImplementation((command) => {
    calls.push(command);
    if (hang) return new Promise(() => undefined);
    if (broken && command === "pill.live.stop") return Promise.reject(new Error("Le cœur ne répond pas."));
    return Promise.resolve(command === "pill.state" ? { ...CLOSED_VIEW, shortcut: "Alt+Space" } : null);
  });
});

const live = (stage: LiveStage, text?: string): PillView => ({
  ...CLOSED_VIEW,
  shortcut: "Alt+Space",
  phase: { kind: "live", stage, ...(text ? { text } : {}) },
});

const pill = () => screen.getByRole("region", { name: "Alfred" });

it("écoute, réflexion puis voix : chaque étape se voit, « Terminer » reste à portée", async () => {
  render(<PillWindow />);
  act(() => native.emit("pill:state", live("listening")));
  expect(await screen.findByText("Je vous écoute. Dites « c’est bon » pour finir.")).toBeInTheDocument();
  expect(pill()).toHaveAttribute("data-state", "listening");
  // Le micro ouvert se voit : le flux suit ses niveaux.
  act(() => {
    for (const rms of [0.01, 0.08, 0.12]) native.emit("voice:event", { type: "level", rms });
  });
  expect(usePill.getState().levels).toHaveLength(3);
  expect(screen.getByRole("img", { name: "Écoute en cours" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Terminer" })).toBeInTheDocument();

  act(() => native.emit("pill:state", live("thinking", "Quelle heure est-il à Tokyo ?")));
  expect(await screen.findByText("Quelle heure est-il à Tokyo ?")).toBeInTheDocument();
  expect(pill()).toHaveAttribute("data-state", "thinking");
  expect(screen.getByRole("button", { name: "Terminer" })).toBeInTheDocument();
  // Hors de l’écoute, un niveau du micro ne redessine rien.
  act(() => native.emit("voice:event", { type: "level", rms: 0.2 }));
  expect(usePill.getState().levels).toHaveLength(3);

  act(() => native.emit("pill:state", live("speaking", "Il est 18 h 42 à Tokyo.")));
  expect(await screen.findByText("Il est 18 h 42 à Tokyo.")).toBeInTheDocument();
  expect(pill()).toHaveAttribute("data-state", "speaking");
  expect(screen.getByRole("img", { name: "Réponse à voix haute" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Arrêter la voix" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Terminer" })).toBeInTheDocument();

  // La réécoute repart d’un flux vide.
  act(() => native.emit("pill:state", live("listening")));
  await waitFor(() => expect(pill()).toHaveAttribute("data-state", "listening"));
  expect(usePill.getState().levels).toEqual([]);
  // La fenêtre ne lit rien elle-même : le cœur dit la phrase.
  expect(calls.filter((command) => command.startsWith("voice.speak"))).toEqual([]);
});

it("pendant un appel, la réponse se lit au lieu de se dire ; l’écoute continue, « Fermer » la retire (AP-72)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", live("listening", "Il est 18 h 42 à Tokyo.")));
  expect(await screen.findByText("Il est 18 h 42 à Tokyo.")).toBeInTheDocument();
  expect(pill()).toHaveAttribute("data-state", "listening");
  expect(screen.queryByRole("button", { name: "Arrêter la voix" })).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Fermer" }));
  expect(calls).toContain("pill.live.silence");
  expect(calls).not.toContain("pill.live.stop");
});

it("« Arrêter la voix » coupe Alfred sans finir la conversation ; « Terminer » la finit", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", live("speaking", "J’ai préparé une réponse à Paul.")));
  await user.click(await screen.findByRole("button", { name: "Arrêter la voix" }));
  expect(calls).toContain("pill.live.silence");
  expect(calls).not.toContain("pill.live.stop");

  await user.click(screen.getByRole("button", { name: "Terminer" }));
  expect(calls).toContain("pill.live.stop");
  // Le cœur ferme la pastille quand la conversation finit.
  act(() => native.emit("pill:state", { ...CLOSED_VIEW, shortcut: "Alt+Space" }));
  await waitFor(() => expect(pill()).toHaveAttribute("data-state", "idle"));
});

it("Échap finit la conversation côté cœur", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", live("listening")));
  await user.click(await screen.findByRole("button", { name: "Terminer" }));
  calls.length = 0;
  // Le focus est dans la pastille (clic) : Échap appelle `onDismiss`.
  screen.getByRole("button", { name: "Terminer" }).focus();
  await user.keyboard("{Escape}");
  expect(calls).toEqual(["pill.dismiss"]);
});

it("un cœur qui ne répond jamais ne fige ni la pastille ni ses boutons", async () => {
  const user = userEvent.setup();
  hang = true;
  const started = performance.now();
  render(<PillWindow />);
  act(() => native.emit("pill:state", live("listening")));
  expect(await screen.findByText("Je vous écoute. Dites « c’est bon » pour finir.")).toBeInTheDocument();
  expect(performance.now() - started).toBeLessThan(1000);
  await user.click(screen.getByRole("button", { name: "Terminer" }));
  await user.click(screen.getByRole("button", { name: "Terminer" }));
  expect(calls.filter((command) => command === "pill.live.stop")).toHaveLength(2);
  // Toujours là, toujours cliquable : la vue suivante du cœur décidera.
  expect(screen.getByRole("button", { name: "Terminer" })).toBeEnabled();
});

it("un arrêt refusé par le cœur se dit dans la pastille ; « Fermer » retire l’avis, la barre reste", async () => {
  const user = userEvent.setup();
  broken = true;
  render(<PillWindow />);
  act(() => native.emit("pill:state", live("thinking")));
  await user.click(await screen.findByRole("button", { name: "Terminer" }));
  expect(await screen.findByText("Le cœur ne répond pas.")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Fermer" }));
  expect(screen.queryByText("Le cœur ne répond pas.")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Terminer" })).toBeEnabled();
  expect(calls).not.toContain("pill.dismiss");
});

/** Barres de la voix qui ondulent d’elles-mêmes (socle-ui, sans niveaux). */
const waving = () => pill().querySelectorAll(".socle-voice-bar[data-idle]").length;

it.each([
  ["touche tenue", { ...CLOSED_VIEW, phase: { kind: "listening" } } as PillView],
  ["mains libres", { ...CLOSED_VIEW, phase: { kind: "listening" }, handsFree: true } as PillView],
  ["en continu", live("listening")],
])("l’écoute s’anime dès le départ, avant le premier niveau du micro : %s (AP-70)", async (_, view) => {
  render(<PillWindow />);
  for (let turn = 0; turn < 2; turn += 1) {
    act(() => native.emit("pill:state", view));
    // Micro qui s’ouvre, modèle qui se charge : l’écoute se voit déjà.
    expect(pill()).toHaveAttribute("data-state", "listening");
    expect(screen.getByRole("img", { name: "Écoute en cours" })).toBeInTheDocument();
    expect(waving()).toBeGreaterThan(0);
    // Puis les barres suivent la voix.
    act(() => native.emit("voice:event", { type: "level", rms: 0.1 }));
    expect(waving()).toBe(0);
    expect(pill().querySelector('.socle-voice-bar[style*="0.71"]')).not.toBeNull();
    // La réécoute repart de même.
    act(() => native.emit("pill:state", { ...CLOSED_VIEW, phase: { kind: "thinking" } }));
  }
});

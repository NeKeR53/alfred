/** L’écoute dans la pastille : ses vagues se voient dès le départ (AP-70). */
import { act, render, screen } from "@testing-library/react";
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

import { PLACE } from "../../../tests/support/pillPlace";
import { levelOf } from "../../lib/level";
import { invoke } from "../../lib/native";
import { CLOSED_VIEW, type PillView } from "./core";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";

beforeEach(() => {
  native.handlers.clear();
  usePill.setState({
    view: CLOSED_VIEW,
    place: PLACE,
    error: null,
    level: undefined,
    transcript: "",
    speaking: false,
    muted: null,
    sheet: null,
  });
  vi.mocked(invoke).mockImplementation((command) =>
    Promise.resolve(command === "pill.state" ? { ...CLOSED_VIEW, shortcut: "Alt+Space" } : null),
  );
});

const pill = () => screen.getByRole("region", { name: "Alfred" });

it.each([
  ["touche tenue", { ...CLOSED_VIEW, phase: { kind: "listening" } } as PillView],
  ["mains libres", { ...CLOSED_VIEW, phase: { kind: "listening" }, handsFree: true } as PillView],
])("l’écoute se voit dès le départ, avant le premier niveau du micro : %s (AP-70)", async (_, view) => {
  render(<PillWindow />);
  for (let turn = 0; turn < 2; turn += 1) {
    act(() => native.emit("pill:state", view));
    // Micro qui s’ouvre, modèle qui se charge : les vagues respirent déjà.
    expect(pill()).toHaveAttribute("data-state", "listening");
    expect(usePill.getState().level).toBeUndefined();
    expect(pill().querySelectorAll('svg[viewBox="0 0 800 40"]').length).toBeGreaterThan(0);
    // Puis elles suivent la voix ; la réécoute repart de même.
    act(() => native.emit("voice:event", { type: "level", rms: 0.1 }));
    expect(usePill.getState().level).toBe(levelOf(0.1));
    act(() => native.emit("pill:state", { ...CLOSED_VIEW, phase: { kind: "thinking" } }));
  }
});

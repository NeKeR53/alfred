import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});

import { type AgentSlot, AgentSlots, SETTLE_MS, type SlotGeometry } from "./agentSlots";
import { type FrameIdentity, frameServices } from "./frameBridge";

const identity: FrameIdentity = { kind: "page", module: "docs", reference: "docs/accueil" };
const slot: AgentSlot = { slot: "e1", kind: "conversation", conversation: "c", fill: false, canCreate: false };
const rect = { x: 0, y: 0, width: 400, height: 400 };
const container = () => {
  const element = document.createElement("div");
  Object.defineProperty(element, "clientWidth", { value: 800 });
  Object.defineProperty(element, "clientHeight", { value: 600 });
  return element;
};

afterEach(() => vi.useRealTimers());

it("un clic juste après un déplacement de l’emplacement n’accorde rien", () => {
  const clicked = vi.fn();
  frameServices.renderAgentSlot = () => (
    <button type="button" onClick={clicked}>
      Autoriser
    </button>
  );
  let now = 10_000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  const box = container();
  const view = (geometry: SlotGeometry, shown = true) => (
    <AgentSlots
      identity={identity}
      slots={new Map([["e1", { slot, geometry }]])}
      shown={shown}
      container={box}
      onAction={() => undefined}
    />
  );
  const still = { rect, visible: rect, covered: [] };
  const { rerender } = render(view(still));
  const press = () => fireEvent.click(screen.getByText("Autoriser"));
  press();
  expect(clicked).not.toHaveBeenCalled();
  now += SETTLE_MS;
  press();
  expect(clicked).toHaveBeenCalledTimes(1);
  // La page glisse l’emplacement sous le pointeur : le clic suivant est ignoré.
  const slid = { ...rect, y: 60 };
  rerender(view({ rect: slid, visible: slid, covered: [] }));
  press();
  expect(clicked).toHaveBeenCalledTimes(1);
  // Recouverte ou masquée, la vue est inerte.
  rerender(view({ ...still, covered: [{ x: 10, y: 10, width: 30, height: 30 }] }));
  expect(document.querySelector("[data-agent-slot]")).toHaveAttribute("inert");
  rerender(view(still, false));
  expect(document.querySelector("[data-agent-slot]")).toHaveAttribute("inert");
});

it("seule conversation en pleine page d’une page : la coquille lui donne la barre du haut", () => {
  const seen: Record<string, boolean | undefined> = {};
  frameServices.renderAgentSlot = (_identity, placed) => {
    seen[placed.slot] = placed.topbar;
    return null;
  };
  const geometry = { rect, visible: rect, covered: [] };
  const view = (entries: AgentSlot[], who = identity) => (
    <AgentSlots
      identity={who}
      slots={new Map(entries.map((entry) => [entry.slot, { slot: entry, geometry }]))}
      shown
      container={container()}
      onAction={() => undefined}
    />
  );
  const full = { ...slot, fill: true };
  const list: AgentSlot = { ...slot, slot: "e2", kind: "list" };
  const { rerender } = render(view([full, list]));
  expect(seen).toEqual({ e1: true, e2: undefined });
  rerender(view([full, { ...full, slot: "e3" }]));
  expect(seen).toMatchObject({ e1: undefined, e3: undefined });
  rerender(view([slot]));
  expect(seen.e1).toBeUndefined();
  rerender(view([full], { ...identity, kind: "panel", host: "docs/accueil" }));
  expect(seen.e1).toBeUndefined();
});

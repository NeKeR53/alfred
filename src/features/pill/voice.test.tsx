/**
 * Voix de la pastille (AP-11) : la fenêtre ne lit jamais rien elle-même (le cœur dit la phrase utile après une
 * demande dite) ; tant qu’Alfred parle, « Arrêter la voix » coupe la lecture tout de suite, et Échap ferme la pastille,
 * ce qui coupe aussi la voix côté cœur. Un cœur qui ne répond jamais ne fige pas le bouton.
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

import { PLACE } from "../../../tests/support/pillPlace";
import { invoke } from "../../lib/native";
import { CLOSED_VIEW, type PillView } from "./core";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";

let view: PillView;
let calls: string[];
/** Le cœur ne répond jamais. */
let hang: boolean;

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
  view = { ...CLOSED_VIEW, shortcut: "Alt+Space" };
  calls = [];
  hang = false;
  vi.mocked(invoke).mockImplementation((command) => {
    calls.push(command);
    if (hang) return new Promise(() => undefined);
    return Promise.resolve(command === "pill.state" ? view : null);
  });
});

const reply = (text: string): PillView => ({ ...view, phase: { kind: "reply", text } });

it("la fenêtre ne lit rien elle-même ; « Arrêter la voix » paraît pendant la lecture et la coupe", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", reply("Il est 18 h 42 à Tokyo.")));
  expect(await screen.findByText("Il est 18 h 42 à Tokyo.")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Arrêter la voix" })).not.toBeInTheDocument();

  act(() => native.emit("voice:event", { type: "speech_started" }));
  await user.click(await screen.findByRole("button", { name: "Arrêter la voix" }));
  expect(calls).toContain("voice.speak.stop");
  // Coupée : le bouton part tout de suite, la réponse reste affichée.
  await waitFor(() => expect(screen.queryByRole("button", { name: "Arrêter la voix" })).not.toBeInTheDocument());
  expect(screen.getByText("Il est 18 h 42 à Tokyo.")).toBeInTheDocument();
  // Aucune lecture n’est lancée par la fenêtre : c’est le cœur qui parle, après une demande dite.
  expect(calls.filter((command) => command.startsWith("voice.speak") && command !== "voice.speak.stop")).toEqual([]);
});

it("une réponse longue passe en une phrase dans la barre ; « Arrêter la voix » est là, puis part (AP-145)", async () => {
  render(<PillWindow />);
  const phase = {
    kind: "report" as const,
    id: "news:1",
    at: 1,
    conversation: "c1",
    text: "Dix mails attendent.",
    say: "Dix mails attendent.",
  };
  act(() => native.emit("pill:state", { ...view, phase }));
  act(() => native.emit("voice:event", { type: "speech_started" }));
  expect(await screen.findByRole("button", { name: "Arrêter la voix" })).toBeInTheDocument();
  expect(screen.getByText("Dix mails attendent.")).toBeInTheDocument();
  act(() => native.emit("voice:event", { type: "speech_finished", interrupted: false }));
  await waitFor(() => expect(screen.queryByRole("button", { name: "Arrêter la voix" })).not.toBeInTheDocument());
});

it("Échap ferme la pastille pendant la lecture : le cœur coupe la voix", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", reply("C’est envoyé à Paul.")));
  act(() => native.emit("voice:event", { type: "speech_started" }));
  const stop = await screen.findByRole("button", { name: "Arrêter la voix" });
  stop.focus();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(calls).toContain("pill.dismiss"));
});

it("un cœur qui ne répond jamais n’empêche ni l’affichage ni l’arrêt de la voix", async () => {
  hang = true;
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", reply("Deux tickets sont ouverts.")));
  act(() => native.emit("voice:event", { type: "speech_started" }));
  await user.click(await screen.findByRole("button", { name: "Arrêter la voix" }));
  expect(calls).toContain("voice.speak.stop");
  expect(screen.queryByRole("button", { name: "Arrêter la voix" })).not.toBeInTheDocument();
  expect(screen.getByText("Deux tickets sont ouverts.")).toBeInTheDocument();
});

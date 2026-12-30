/**
 * La réunion à l’écran : la carte de la conversation, l’affichage en grand et le signe près de l’heure. Un cœur qui ne
 * répond jamais laisse le titre et « Arrêter » ; un geste refusé se dit et le texte reste.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  const handlers = new Map<string, Array<(payload: unknown) => void>>();
  return {
    handlers,
    emit(name: string, payload: unknown) {
      for (const handler of [...(handlers.get(name) ?? [])]) handler(payload);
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
import { meetingCards } from "../agent/lib/meetingCards";
import { CLOSED_VIEW, type PillView } from "../pill/core";
import { OverlayWindow } from "../pill/OverlayWindow";
import { PillWindow } from "../pill/PillWindow";
import { usePill } from "../pill/store";
import { MeetingLiveView } from "./MeetingLive";

let calls: [string, Record<string, unknown> | undefined][];
let meeting: Record<string, unknown>;
let hang: boolean;
let refuse: string | null;
let view: PillView;

beforeEach(() => {
  native.handlers.clear();
  calls = [];
  hang = false;
  refuse = null;
  view = CLOSED_VIEW;
  usePill.setState({ view, place: PLACE, error: null, transcript: "", speaking: false, muted: null, sheet: null });
  meeting = {
    title: "Point projet",
    status: "recording",
    segments: [
      { idx: 0, startMs: 0, endMs: 2_000, text: "On commence par le budget.", speaker: 0 },
      { idx: 1, startMs: 3_000, endMs: 5_000, text: "Il est validé.", speaker: 1 },
    ],
    speakers: [
      { speaker: 0, name: "Claire", named: true },
      { speaker: 1, name: "Locuteur 2", named: false },
    ],
    summary: null,
  };
  vi.mocked(invoke).mockImplementation((command, args) => {
    calls.push([command, args]);
    if (hang) return new Promise(() => undefined);
    if (command === refuse) return Promise.reject(new Error("Le micro est occupé."));
    if (command === "meetings.get") return Promise.resolve(structuredClone(meeting)) as Promise<never>;
    if (command === "meetings.voices.list") return Promise.resolve([{ name: "Paul" }]) as Promise<never>;
    if (command === "pill.state") return Promise.resolve(view) as Promise<never>;
    if (command === "pill.place") return Promise.resolve(PLACE) as Promise<never>;
    if (command === "voice.muted") return Promise.resolve({ reason: null }) as Promise<never>;
    return Promise.resolve(null) as Promise<never>;
  });
});

const called = (command: string) => calls.filter(([name]) => name === command).map(([, args]) => args);

it("montre le titre et « Arrêter » même si le cœur ne répond jamais, puis chaque phrase dès qu’elle est dite", async () => {
  hang = true;
  render(<MeetingLiveView id="c1" title="Point projet" status="recording" />);
  expect(screen.getByText("Point projet")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: /Arrêter/ })).toBeInTheDocument();
  act(() =>
    native.emit("meetings:segment", {
      id: "c1",
      segment: { idx: 0, startMs: 0, endMs: 1_000, text: "Bonjour à tous.", speaker: null },
    }),
  );
  expect(await screen.findByText("Bonjour à tous.")).toBeInTheDocument();
});

it("nomme une voix tout de suite, sans garder sa voix si la case reste vide", async () => {
  const user = userEvent.setup();
  render(<MeetingLiveView id="c2" title="Point projet" status="recording" />);
  await user.click(await screen.findByRole("button", { name: /Locuteur 2/ }));
  const box = await screen.findByRole("checkbox", { name: /voix/ });
  expect(box).not.toBeChecked();
  await user.type(screen.getByRole("textbox"), "Julie{Enter}");
  await waitFor(() =>
    expect(called("meetings.speaker.rename")).toEqual([{ id: "c2", speaker: 1, name: "Julie", remember: false }]),
  );
  expect(await screen.findByText("Julie")).toBeInTheDocument();
});

it("fait réécouter la phrase d’où la fiche s’ouvre", async () => {
  const user = userEvent.setup();
  render(<MeetingLiveView id="c6" title="Point projet" status="recording" />);
  await user.click(await screen.findByRole("button", { name: /Locuteur 2/ }));
  await user.click(await screen.findByRole("button", { name: /Écouter/ }));
  const asked = called("meetings.voice.play") as { startMs?: number }[];
  expect(asked).toEqual([{ id: "c6", speaker: 1, play: true, startMs: expect.any(Number) }]);
});

it("un geste refusé se dit, et le texte reste", async () => {
  const user = userEvent.setup();
  refuse = "meetings.record.stop";
  render(<MeetingLiveView id="c3" title="Point projet" status="recording" />);
  await screen.findByText("Il est validé.");
  await user.click(screen.getByRole("button", { name: /Arrêter/ }));
  expect(await screen.findByText(/Le micro est occupé/)).toBeInTheDocument();
  expect(screen.getByText("Il est validé.")).toBeInTheDocument();
  expect(await screen.findByRole("button", { name: /Arrêter/ })).toBeInTheDocument();
});

it("en grand : la réunion en direct, puis le compte rendu à côté ; Échap la ferme sans arrêter l’écoute", async () => {
  const user = userEvent.setup();
  view = { ...CLOSED_VIEW, meeting: { id: "c4", view: "transcript" } };
  render(<OverlayWindow />);
  const sheet = await screen.findByRole("article");
  expect(await within(sheet).findByText("On commence par le budget.")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Arrêter/ })).toBeNull();
  meeting = { ...meeting, status: "ready", summary: { summary: "Budget validé.", decisions: [], actions: [] } };
  act(() => native.emit("meetings:changed", { id: "c4" }));
  expect(await screen.findByText("Budget validé.")).toBeInTheDocument();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(called("pill.meeting")).toHaveLength(1));
  expect(called("meetings.record.stop")).toHaveLength(0);
});

it("le signe reste près de l’heure et « Arrêter » arrête l’écoute", async () => {
  const user = userEvent.setup();
  view = { ...CLOSED_VIEW, recording: { meeting: "c5", title: "Point projet", phase: "on" } };
  render(<PillWindow />);
  const sign = await screen.findByRole("group", { name: "Réunion : Point projet" });
  act(() => native.emit("meetings:level", { id: "c5", mic: 0.1, system: 0, heard: true, elapsedMs: 743_000 }));
  expect(await within(sign).findByText("12:23")).toBeInTheDocument();
  await user.click(within(sign).getByRole("button", { name: /Arrêter/ }));
  expect(called("meetings.record.stop")).toHaveLength(1);
  act(() => native.emit("pill:state", CLOSED_VIEW));
  await waitFor(() => expect(screen.queryByRole("group", { name: "Réunion : Point projet" })).toBeNull());
});

it("reconnaît la carte dans la sortie de chaque harnais, une fois par réunion", () => {
  const output = JSON.stringify(
    { shown: "conversation", meetingCard: "m1", title: "Point « budget »", status: "recording" },
    null,
    2,
  );
  const shell = (id: string, content: string, status: "completed" | "failed" = "completed") => ({
    kind: "activity" as const,
    id,
    activityKind: "command" as const,
    title: "Commande",
    detail: "alfred meeting_show",
    content,
    status,
  });
  const nested = JSON.stringify({ content: [{ type: "text", text: output }] });
  const expected = [{ meeting: "m1", title: "Point « budget »", status: "recording" }];
  const cards = (...items: ReturnType<typeof shell>[]) => meetingCards({ items } as Parameters<typeof meetingCards>[0]);
  expect(cards(shell("a", output))).toEqual(expected);
  expect(cards(shell("b", nested), shell("c", output))).toEqual(expected);
  expect(cards(shell("d", output, "failed"))).toEqual([]);
  expect(cards({ ...shell("e", output), detail: "cat sortie.json" })).toEqual([]);
});

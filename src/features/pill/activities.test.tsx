/**
 * Activités en arrière-plan dans la pastille (AP-10, AP-39) : celle d’Alfred en bas avec « Arrêter » et
 * « Ouvrir », les autres en haut, rien de masqué pendant un échange, un arrêt refusé dit dans la pastille, Échap, un
 * cœur qui ne répond jamais, et les niveaux du son qui ne redessinent pas toute la fenêtre.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react";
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

/** Rendus des composants qui traduisent : la fenêtre de la pastille et `ActivityPill`, pas les lignes d’activité. */
const renders = vi.hoisted(() => ({ count: 0 }));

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

vi.mock("../../i18n", async (original) => {
  const real = await original<typeof import("../../i18n")>();
  return {
    ...real,
    useT: () => {
      renders.count += 1;
      return real.useT();
    },
  };
});

import { invoke } from "../../lib/native";
import { unitsOf } from "./ActivityPill";
import { type ActivitiesView, NO_ACTIVITIES, type PillActivity, useActivities } from "./activities";
import { CLOSED_VIEW, type PillPhase, type PillView } from "./api";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";

const NOW = Date.now();

const listening: PillActivity = {
  id: "meeting:m1",
  kind: "listening",
  label: "J’écoute la réunion",
  source: "Alfred",
  startedAt: NOW,
  stoppable: true,
  open: { kind: "page", target: "reunions" },
};

const reading: PillActivity = {
  id: "a2",
  kind: "reading",
  label: "Je lis les tickets du sprint",
  detail: "12 sur 40",
  progress: 0.3,
  source: "Alfred",
  startedAt: NOW - 5 * 60_000,
  stoppable: true,
  open: { kind: "conversation", target: "c1" },
};

let pill: PillView;
let activities: ActivitiesView | "never" | Error;
let stopAnswer: { stopped: boolean; message?: string | null };
let calls: { command: string; args: unknown }[];

beforeEach(() => {
  native.handlers.clear();
  renders.count = 0;
  usePill.setState({ view: CLOSED_VIEW, error: null, levels: [], transcript: "", selected: null });
  useActivities.setState({ view: NO_ACTIVITIES, levels: [], notice: null });
  pill = { ...CLOSED_VIEW, shortcut: "Alt+Space" };
  activities = { activities: [listening, reading], shown: true };
  stopAnswer = { stopped: true, message: null };
  calls = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "pill.activities.state") {
      if (activities === "never") return new Promise(() => undefined);
      if (activities instanceof Error) throw activities;
      return activities;
    }
    if (command === "pill.activities.stop") return stopAnswer;
    if (command === "pill.activities.open" || command === "pill.activities.hide") return activities;
    return pill;
  });
});

const top = () => screen.getByRole("region", { name: "Agents au travail" });
const bottom = () => screen.getByRole("region", { name: "Alfred" });

const sent = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);

it("sans activité, rien ne se monte ; une activité annoncée par le cœur fait paraître la pastille", async () => {
  activities = { activities: [], shown: true };
  render(<PillWindow />);
  await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
  expect(screen.queryByRole("region", { name: "Alfred" })).not.toBeInTheDocument();

  act(() => native.emit("pill:activities", { activities: [reading], shown: true }));
  expect(await screen.findByText("Je lis les tickets du sprint")).toBeInTheDocument();
  expect(screen.getByText("12 sur 40 · 30 % · Depuis 5 min")).toBeInTheDocument();
});

it("l’activité principale est en bas, les autres en haut ; un clic en haut les échange", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  expect(
    await within(await screen.findByRole("region", { name: "Alfred" })).findByText("J’écoute la réunion"),
  ).toBeInTheDocument();
  expect(within(top()).getByText("Je lis les tickets du sprint")).toBeInTheDocument();
  expect(within(top()).getByText("30 %")).toBeInTheDocument();
  expect(document.querySelector("[aria-expanded]")).toBeNull();

  await user.click(within(bottom()).getByRole("button", { name: "Arrêter" }));
  await waitFor(() => expect(sent("pill.activities.stop")).toEqual([{ id: "meeting:m1" }]));

  await user.click(within(top()).getByRole("button", { name: /Je lis les tickets/ }));
  expect(within(bottom()).getByText("12 sur 40 · 30 % · Depuis 5 min")).toBeInTheDocument();
  expect(within(top()).getByText("J’écoute la réunion")).toBeInTheDocument();
  await user.click(within(bottom()).getByRole("button", { name: "Ouvrir" }));
  expect(sent("pill.activities.open")).toEqual([{ id: "a2" }]);

  // Finie, l’activité choisie laisse la place à celle d’Alfred ; plus rien : la pastille disparaît.
  act(() => native.emit("pill:activities", { activities: [listening], shown: true }));
  await waitFor(() => expect(within(bottom()).getByText("J’écoute la réunion")).toBeInTheDocument());
  expect(screen.queryByRole("region", { name: "Agents au travail" })).not.toBeInTheDocument();
  act(() => native.emit("pill:activities", { activities: [], shown: false }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "Alfred" })).not.toBeInTheDocument());
});

it("un arrêt impossible se dit dans la pastille, et l’activité reste", async () => {
  stopAnswer = { stopped: false, message: "Cette activité n’a pas pu être arrêtée d’ici : Aucune réunion en cours." };
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.click(await screen.findByRole("button", { name: "Arrêter" }));
  expect(await screen.findByText(/n’a pas pu être arrêtée d’ici : Aucune réunion en cours/)).toBeInTheDocument();

  await user.click(screen.getByRole("button", { name: "Fermer" }));
  // L’activité reste.
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();
});

it("rien n’est masqué quand on parle à Alfred : son activité monte en haut, puis redescend", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();
  const question = {
    id: "q1",
    conversation: "c1",
    agent: "Builder",
    question: "Je publie ?",
    items: [],
    choices: [{ id: "oui", label: "Oui" }],
    actions: [],
    askedAt: 1,
  };
  const exchanges: [PillPhase, string, Partial<PillView>?][] = [
    [{ kind: "listening" }, "Je vous écoute…"],
    [{ kind: "thinking" }, "Alfred réfléchit…"],
    [{ kind: "reply", text: "C’est noté." }, "C’est noté."],
    [{ kind: "thinking" }, "Je publie ?", { question }],
  ];
  for (const [phase, shown, extra] of exchanges) {
    act(() => native.emit("pill:state", { ...pill, ...extra, phase }));
    expect(await screen.findByText(shown)).toBeInTheDocument();
    expect(within(top()).getByText("J’écoute la réunion")).toBeInTheDocument();
    expect(within(top()).getByText("Je lis les tickets du sprint")).toBeInTheDocument();
  }
  // Un autre agent qu’Alfred se nomme dans sa carte.
  expect(screen.getByText("Builder")).toBeInTheDocument();
  act(() => native.emit("pill:levels", { id: "meeting:m1", rms: 0.1 }));
  expect(useActivities.getState().levels).toHaveLength(1);

  // Pendant l’échange, un clic montre l’activité et ses boutons sans fermer l’échange ; un second la referme.
  expect(screen.queryByRole("button", { name: "Arrêter" })).not.toBeInTheDocument();
  await user.click(within(top()).getByRole("button", { name: /J’écoute la réunion/ }));
  expect(screen.getByText("Je publie ?")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Arrêter" }));
  expect(sent("pill.activities.stop")).toEqual([{ id: "meeting:m1" }]);
  await user.click(within(top()).getByRole("button", { name: /J’écoute la réunion/ }));
  expect(screen.queryByRole("button", { name: "Arrêter" })).not.toBeInTheDocument();

  act(() => native.emit("pill:state", { ...pill, phase: { kind: "closed" } }));
  await waitFor(() => expect(within(bottom()).getByText("J’écoute la réunion")).toBeInTheDocument());
  expect(within(top()).queryByText("J’écoute la réunion")).not.toBeInTheDocument();
});

it("Alfred d’abord, puis les agents qui ont une activité, puis les délégués sans activité ; chacun une fois", () => {
  const builder = { id: "builder", name: "Builder" };
  const scout = { id: "scout", name: "Scout" };
  const built: PillActivity = { ...reading, id: "a3", source: "Builder" };
  const units = unitsOf([built, listening], [{ id: "alfred", name: "Alfred" }, builder, scout]);
  expect(units.map((unit) => unit.id)).toEqual(["meeting:m1", "a3", "agent:scout"]);
  expect(units[1]?.worker).toEqual(builder);
});

it("le réglage éteint ou Échap (shown faux) ne montrent pas la pastille, même avec des activités", async () => {
  activities = { activities: [listening], shown: false };
  render(<PillWindow />);
  await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
  expect(screen.queryByText("J’écoute la réunion")).not.toBeInTheDocument();
});

it("la fenêtre s’affiche quand le cœur ne répond jamais ; une lecture en panne se dit au lieu d’une absence", async () => {
  activities = "never";
  const started = performance.now();
  const { unmount } = render(<PillWindow />);
  expect(performance.now() - started).toBeLessThan(1000);
  // Une question reste montrée, l’attente des activités ne la bloque pas.
  act(() =>
    native.emit("pill:state", {
      ...pill,
      question: {
        id: "q1",
        conversation: "c1",
        agent: "Alfred",
        question: "On ferme le ticket ?",
        items: [],
        choices: [],
        actions: [{ id: "yes", label: "Oui", primary: true }],
        askedAt: 1,
      },
    }),
  );
  expect(await screen.findByText("On ferme le ticket ?")).toBeInTheDocument();
  unmount();

  activities = new Error("cœur injoignable");
  render(<PillWindow />);
  expect(await screen.findByText("cœur injoignable")).toBeInTheDocument();
});

it("les niveaux du son ne redessinent que les activités, jamais la fenêtre", async () => {
  render(<PillWindow />);
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();
  const before = renders.count;
  act(() => {
    for (let index = 0; index < 30; index += 1) native.emit("pill:levels", { id: "meeting:m1", rms: 0.02 * index });
  });
  // Les niveaux d’une autre activité que la principale sont ignorés.
  act(() => native.emit("pill:levels", { id: "a2", rms: 0.5 }));
  expect(useActivities.getState().levels).toHaveLength(7);
  expect(renders.count).toBe(before);
});

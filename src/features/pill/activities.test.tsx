/**
 * Activités en arrière-plan dans la pastille (AP-10) : la pastille compacte, la liste dépliée avec « Arrêter » et
 * « Ouvrir », un arrêt refusé dit dans la pastille, la question qui passe devant, Échap, un cœur qui ne répond jamais,
 * et les niveaux du son qui ne redessinent pas toute la fenêtre.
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

/** Rendus des composants qui traduisent : la fenêtre de la pastille et `ActivityPill`, pas la pastille compacte. */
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
import { type ActivitiesView, NO_ACTIVITIES, type PillActivity, useActivities } from "./activities";
import { CLOSED_VIEW, type PillView } from "./api";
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
  useActivities.setState({ view: NO_ACTIVITIES, levels: [], expanded: false, notice: null });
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

const sent = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);

it("sans activité, rien ne se monte ; une activité annoncée par le cœur fait paraître la pastille compacte", async () => {
  activities = { activities: [], shown: true };
  render(<PillWindow />);
  await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
  expect(screen.queryByRole("region", { name: "Alfred" })).not.toBeInTheDocument();

  act(() => native.emit("pill:activities", { activities: [reading], shown: true }));
  expect(await screen.findByText("Je lis les tickets du sprint")).toBeInTheDocument();
  // Une seule activité : pas de « +n ».
  expect(screen.queryByText("+1")).not.toBeInTheDocument();
});

it("la pastille compacte montre l’écoute d’abord et « +n », puis se déplie en liste avec Arrêter et Ouvrir", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const compact = await screen.findByRole("button", { name: /J’écoute la réunion · Voir les activités en cours/ });
  expect(screen.getByText("+1")).toBeInTheDocument();
  expect(screen.queryByText("Je lis les tickets du sprint")).not.toBeInTheDocument();

  await user.click(compact);
  const list = await screen.findByRole("region", { name: /2 activités en cours/ });
  expect(within(list).getByText("J’écoute la réunion")).toBeInTheDocument();
  expect(within(list).getByText("Je lis les tickets du sprint")).toBeInTheDocument();
  // La précision et la durée partagent la deuxième ligne.
  expect(within(list).getByText("12 sur 40 · Depuis 5 min")).toBeInTheDocument();

  const rows = within(list).getAllByRole("listitem");
  await user.click(within(rows[1]).getByRole("button", { name: "Ouvrir" }));
  await user.click(within(rows[0]).getByRole("button", { name: "Arrêter" }));
  await waitFor(() => expect(sent("pill.activities.stop")).toEqual([{ id: "meeting:m1" }]));
  expect(sent("pill.activities.open")).toEqual([{ id: "a2" }]);
  // Arrêtée, le cœur la retire : la liste suit.
  act(() => native.emit("pill:activities", { activities: [reading], shown: true }));
  await waitFor(() => expect(within(list).queryByText("J’écoute la réunion")).not.toBeInTheDocument());

  // « Replier » revient à la pastille compacte.
  await user.click(within(list).getByRole("button", { name: "Replier" }));
  expect(await screen.findByRole("button", { name: /Je lis les tickets du sprint/ })).toBeInTheDocument();
  // Plus d’activité : la pastille disparaît.
  act(() => native.emit("pill:activities", { activities: [], shown: false }));
  await waitFor(() => expect(screen.queryByText("Je lis les tickets du sprint")).not.toBeInTheDocument());
});

it("un arrêt impossible se dit dans la pastille, et l’activité reste", async () => {
  stopAnswer = { stopped: false, message: "Cette activité n’a pas pu être arrêtée d’ici : Aucune réunion en cours." };
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.click(await screen.findByRole("button", { name: /J’écoute la réunion/ }));
  const list = await screen.findByRole("region", { name: /2 activités en cours/ });
  await user.click(within(within(list).getAllByRole("listitem")[0]).getByRole("button", { name: "Arrêter" }));
  expect(await screen.findByText(/n’a pas pu être arrêtée d’ici : Aucune réunion en cours/)).toBeInTheDocument();

  await user.click(screen.getByRole("button", { name: "Fermer" }));
  // L’activité reste, la liste revient.
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();
});

it("une question ou la dictée passent devant ; l’activité revient ensuite", async () => {
  render(<PillWindow />);
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();

  act(() => native.emit("pill:state", { ...pill, phase: { kind: "listening" } }));
  expect(await screen.findByText("Je vous écoute…")).toBeInTheDocument();
  expect(screen.queryByText("J’écoute la réunion")).not.toBeInTheDocument();

  act(() => native.emit("pill:state", { ...pill, phase: { kind: "closed" } }));
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();
});

it("l’écoute d’une réunion reste visible, avec ses niveaux, pendant qu’Alfred réfléchit, répond ou questionne", async () => {
  render(<PillWindow />);
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();

  act(() => native.emit("pill:state", { ...pill, phase: { kind: "thinking" } }));
  expect(await screen.findByText("Alfred réfléchit…")).toBeInTheDocument();
  expect(screen.getByText("J’écoute la réunion")).toBeInTheDocument();
  act(() => native.emit("pill:levels", { id: "meeting:m1", rms: 0.1 }));
  expect(useActivities.getState().levels).toHaveLength(1);

  act(() => native.emit("pill:state", { ...pill, phase: { kind: "reply", text: "J’écoute." } }));
  expect(await screen.findByText("J’écoute.")).toBeInTheDocument();
  expect(screen.getByText("J’écoute la réunion")).toBeInTheDocument();

  // Une autre activité attend que la pastille soit libre.
  act(() => native.emit("pill:activities", { activities: [reading], shown: true }));
  await waitFor(() => expect(screen.queryByText("J’écoute la réunion")).not.toBeInTheDocument());
  expect(screen.queryByText("Je lis les tickets du sprint")).not.toBeInTheDocument();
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

it("les niveaux du son ne redessinent que la pastille compacte, jamais la fenêtre ni la liste", async () => {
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

/**
 * Activités en arrière-plan dans la pastille (AP-10, AP-39, AP-50) : celle d’Alfred en bas avec « Arrêter » et
 * « Ouvrir », un avatar par agent en haut avec ses tâches au clic, rien de masqué pendant un échange, un arrêt refusé dit dans la pastille, Échap, un
 * cœur qui ne répond jamais, et les niveaux du son qui ne redessinent pas toute la fenêtre.
 */
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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
import { teamOf } from "./ActivityPill";
import { type ActivitiesView, NO_ACTIVITIES, type PillActivity, type PillCard, useActivities } from "./activities";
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
let roster: PillCard[] | "never" | Error;
let stopAnswer: { stopped: boolean; message?: string | null };
let calls: { command: string; args: unknown }[];

beforeEach(() => {
  native.handlers.clear();
  renders.count = 0;
  usePill.setState({ view: CLOSED_VIEW, error: null, levels: [], transcript: "", selected: null });
  useActivities.setState({ view: NO_ACTIVITIES, levels: [], notice: null, roster: [] });
  roster = [];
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
    if (command === "roster.list") {
      if (roster === "never") return new Promise(() => undefined);
      if (roster instanceof Error) throw roster;
      return { agents: roster };
    }
    if (command === "pill.activities.stop" || command === "pill.activities.stopTask") return stopAnswer;
    if (command === "pill.activities.open" || command === "pill.activities.hide") return activities;
    return pill;
  });
});

const top = () => screen.getByRole("region", { name: "Agents" });
const above = (name: RegExp) => within(top()).getByRole("button", { name });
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
  expect(above(/Je lis les tickets/)).toBeInTheDocument();
  expect(document.querySelector("[aria-expanded]")).toBeNull();

  await user.click(within(bottom()).getByRole("button", { name: "Arrêter" }));
  await waitFor(() => expect(sent("pill.activities.stop")).toEqual([{ id: "meeting:m1" }]));

  await user.click(within(top()).getByRole("button", { name: /Je lis les tickets/ }));
  expect(within(bottom()).getByText("12 sur 40 · 30 % · Depuis 5 min")).toBeInTheDocument();
  expect(above(/J’écoute la réunion/)).toBeInTheDocument();
  await user.click(within(bottom()).getByRole("button", { name: "Ouvrir" }));
  expect(sent("pill.activities.open")).toEqual([{ id: "a2" }]);

  // Finie, l’activité choisie laisse la place à celle d’Alfred ; plus rien : la pastille disparaît.
  act(() => native.emit("pill:activities", { activities: [listening], shown: true }));
  await waitFor(() => expect(within(bottom()).getByText("J’écoute la réunion")).toBeInTheDocument());
  expect(screen.queryByRole("region", { name: "Agents" })).not.toBeInTheDocument();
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
    expect(above(/J’écoute la réunion/)).toBeInTheDocument();
    expect(above(/Je lis les tickets/)).toBeInTheDocument();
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
  expect(within(top()).queryByRole("button", { name: /J’écoute la réunion/ })).not.toBeInTheDocument();
});

const mails = { id: "mails", name: "Mails", icon: "mail" };
const jira = { id: "jira", name: "Jira", icon: "ticket" };
const task = {
  conversation: "c7",
  title: "Lire les 10 derniers mails",
  step: "Mail 6 sur 10",
  startedAt: NOW - 120_000,
};

it("chaque agent a ses tâches, une fois ; ce que mène un agent n’est pas une activité d’Alfred", () => {
  const led: PillActivity = { ...reading, id: "a3", source: "Jira", open: { kind: "conversation", target: "c9" } };
  const same: PillActivity = { ...reading, id: "a4", source: "Mails", open: { kind: "conversation", target: "c7" } };
  const { own, agents } = teamOf(
    [led, same, listening],
    [
      { id: "alfred", name: "Alfred", tasks: [] },
      { ...mails, tasks: [task] },
      { id: "neuf", name: "Neuf" },
    ],
    [{ id: "alfred", name: "Alfred" }, mails, jira],
  );
  expect(own.map((activity) => activity.id)).toEqual(["meeting:m1"]);
  expect(agents.map((agent) => [agent.name, agent.tasks.map((one) => one.conversation)])).toEqual([
    ["Mails", ["c7"]],
    ["Jira", ["c9"]],
    ["Neuf", []],
  ]);
});

it("un avatar par agent, au travail ou non ; un clic montre ses tâches, avec « Arrêter » et son fil (AP-50)", async () => {
  roster = [{ id: "alfred", name: "Alfred" }, mails, jira];
  activities = { activities: [], shown: true, workers: [{ ...mails, tasks: [task] }] };
  const user = userEvent.setup();
  render(<PillWindow />);
  const busy = await screen.findByRole("button", { name: "Mails, au travail" });
  expect(await screen.findByRole("button", { name: "Jira" })).toBeInTheDocument();
  expect(within(top()).getAllByRole("button")).toHaveLength(2);
  expect(within(bottom()).getByText("Mails travaille")).toBeInTheDocument();

  await user.click(busy);
  const panel = screen.getByRole("region", { name: /Mails/ });
  expect(within(panel).getByText("Lire les 10 derniers mails")).toBeInTheDocument();
  expect(within(panel).getByText("Mail 6 sur 10 · Depuis 2 min")).toBeInTheDocument();
  await user.click(within(panel).getByRole("button", { name: "Arrêter" }));
  expect(sent("pill.activities.stopTask")).toEqual([{ conversation: "c7" }]);
  await user.click(within(panel).getByRole("button", { name: /Ouvrir le fil/ }));
  expect(sent("pill.open")).toEqual([{ conversation: "agent:mails" }]);
  await user.click(within(panel).getByRole("button", { name: "Fermer" }));
  expect(panel).not.toBeInTheDocument();

  await user.click(screen.getByRole("button", { name: "Jira" }));
  expect(screen.getByText("Aucune tâche en cours")).toBeInTheDocument();
});

it("une liste d’agents lente ou en panne ne retient pas ceux qui travaillent", async () => {
  vi.spyOn(console, "warn").mockImplementation(() => undefined);
  for (const answer of ["never", new Error("cœur occupé")] as const) {
    roster = answer;
    activities = { activities: [], shown: true, workers: [{ ...mails, tasks: [task] }] };
    const { unmount } = render(<PillWindow />);
    expect(await screen.findByRole("button", { name: "Mails, au travail" })).toBeInTheDocument();
    unmount();
  }
});

it("prise hors d’un bouton, la pastille se déplace ; un clic, ou un bouton tenu, ne la bouge pas", async () => {
  render(<PillWindow />);
  const text = await screen.findByText("J’écoute la réunion");
  const drag = (target: Element, distance: number) => {
    fireEvent.pointerDown(target, { button: 0, screenX: 100, screenY: 100 });
    fireEvent.pointerMove(window, { screenX: 100 + distance, screenY: 100 });
    fireEvent.pointerUp(window);
  };
  drag(text, 2);
  drag(within(bottom()).getByRole("button", { name: "Arrêter" }), 40);
  expect(sent("pill.drag")).toHaveLength(0);
  drag(text, 40);
  expect(sent("pill.drag")).toHaveLength(1);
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

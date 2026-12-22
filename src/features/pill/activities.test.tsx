/**
 * Qui travaille, dans la pastille (AP-58) : ce qu’Alfred fait prolonge sa barre à droite avec « Arrêter », toutes ses
 * tâches se lisent au clic sur son avatar ; un avatar par agent, dès l’ouverture (AP-98), avec ses tâches au clic ;
 * rien de masqué pendant un échange, un arrêt refusé dit dans la pastille, Échap, un cœur qui ne répond jamais.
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
import { AgentFaces, teamOf } from "./ActivityPill";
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
  usePill.setState({ view: CLOSED_VIEW, error: null, levels: [], transcript: "", selected: null });
  useActivities.setState({ view: NO_ACTIVITIES, notice: null, roster: [], chosen: null });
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
    if (command === "pill.activities.open") return activities;
    return pill;
  });
});

const top = () => screen.getByRole("region", { name: "Agents" });
const bottom = () => screen.getByRole("region", { name: "Alfred" });

const sent = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);

it("sans activité, la barre est seule, au repos ; une activité annoncée par le cœur la prolonge", async () => {
  activities = { activities: [], shown: true };
  render(<PillWindow />);
  await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
  expect(bottom()).toHaveAttribute("data-state", "idle");
  expect(within(bottom()).queryByRole("group")).not.toBeInTheDocument();

  act(() => native.emit("pill:activities", { activities: [reading], shown: true }));
  expect(await screen.findByText("Je lis les tickets du sprint")).toBeInTheDocument();
  expect(screen.getByText("12 sur 40")).toBeInTheDocument();
});

it("ce qu’Alfred fait prolonge sa barre, avec « Arrêter » ; un clic sur son avatar montre toutes ses tâches", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const own = await within(await screen.findByRole("region", { name: "Alfred" })).findByRole("group", {
    name: "J’écoute la réunion",
  });
  // La barre reste libre pour parler : l’activité est à côté, jamais à la place.
  expect(within(bottom()).getByRole("status", { name: "Je vous écoute dès que vous parlez" })).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Agents" })).not.toBeInTheDocument();
  await user.click(within(own).getByRole("button", { name: "Arrêter" }));
  await waitFor(() => expect(sent("pill.activities.stop")).toEqual([{ id: "meeting:m1" }]));

  expect(screen.queryByText("Je lis les tickets du sprint")).not.toBeInTheDocument();
  const face = within(bottom()).getByRole("button", { name: "Tâches de Alfred" });
  await user.click(face);
  const tasks = screen.getByRole("region", { name: "Tâches de Alfred" });
  expect(within(tasks).getAllByRole("listitem")).toHaveLength(2);
  await user.click(
    within(within(tasks).getByText("Je lis les tickets du sprint").closest("li") as HTMLElement).getByRole("button", {
      name: "Arrêter",
    }),
  );
  expect(sent("pill.activities.stop")).toEqual([{ id: "meeting:m1" }, { id: "a2" }]);
  await user.click(within(tasks).getByRole("button", { name: /Ouvrir/ }));
  expect(sent("pill.activities.open")).toEqual([{ id: "meeting:m1" }]);
  await user.click(face);
  expect(tasks).not.toBeInTheDocument();

  // Plus rien à montrer : la barre reste, seule, et ses tâches reviennent repliées.
  await user.click(face);
  act(() => native.emit("pill:activities", { activities: [], shown: false }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "Tâches de Alfred" })).not.toBeInTheDocument());
  expect(bottom()).toHaveAttribute("data-state", "idle");
  act(() => native.emit("pill:activities", { activities: [listening], shown: true }));
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Tâches de Alfred" })).not.toBeInTheDocument();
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

it("rien n’est masqué quand on parle à Alfred : son activité reste au bout de la barre, en plus court", async () => {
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
  act(() => native.emit("pill:state", { ...pill, phase: { kind: "listening" } }));
  expect(await screen.findByRole("img", { name: "Écoute en cours" })).toBeInTheDocument();
  expect(within(bottom()).getByRole("group", { name: "J’écoute la réunion" })).toBeInTheDocument();
  const exchanges: [PillPhase, string, Partial<PillView>?][] = [
    [{ kind: "thinking" }, "Alfred réfléchit…"],
    [{ kind: "reply", text: "C’est noté." }, "C’est noté."],
    [{ kind: "thinking" }, "Je publie ?", { question }],
  ];
  for (const [phase, shown, extra] of exchanges) {
    act(() => native.emit("pill:state", { ...pill, ...extra, phase }));
    expect(await screen.findByText(shown)).toBeInTheDocument();
    const own = within(bottom()).getByRole("group", { name: "J’écoute la réunion" });
    expect(within(own).getByRole("button", { name: "Arrêter" })).toBeInTheDocument();
  }
  // Un autre agent qu’Alfred se nomme dans sa carte ; Alfred attend la réponse, son anneau s’arrête.
  expect(screen.getByText("Builder")).toBeInTheDocument();
  expect(bottom()).not.toHaveAttribute("data-working");
});

const mails = { id: "mails", name: "Mails", icon: "mail" };
const jira = { id: "jira", name: "Jira", icon: "ticket" };
const task = {
  conversation: "c7",
  title: "Lire les 10 derniers mails",
  step: "Mail 6 sur 10",
  startedAt: NOW - 120_000,
};

it("l’avatar d’un agent porte son logo, ou sa couleur (D-722)", () => {
  const iconUrl = "data:image/svg+xml;base64,PHN2Zy8+";
  const { agents } = teamOf(
    { activities: [], shown: true, workers: [{ ...mails, tasks: [task] }], rested: [jira] },
    [
      { ...mails, iconUrl },
      { ...jira, hue: "green" },
    ],
    "Alfred",
  );
  const { container } = render(<AgentFaces agents={agents} selectedId={null} onSelect={() => {}} />);
  const faces = [...container.querySelectorAll(".socle-avatar")];
  expect(faces[0]?.querySelector("img")?.getAttribute("src")).toBe(iconUrl);
  expect(faces[1]?.querySelector("img")).toBeNull();
  expect(faces[1]?.getAttribute("style")).toContain("--hue-green");
});

it("chaque agent a ses tâches, une fois ; ce que mène un agent n’est pas une activité d’Alfred", () => {
  const led: PillActivity = { ...reading, id: "a3", source: "Jira", open: { kind: "conversation", target: "c9" } };
  const same: PillActivity = { ...reading, id: "a4", source: "Mails", open: { kind: "conversation", target: "c7" } };
  const { own, agents, alfred } = teamOf(
    {
      activities: [led, same, listening],
      shown: true,
      workers: [
        { id: "alfred", name: "Alfred", tasks: [] },
        { id: "neuf", name: "Neuf" },
        { ...mails, tasks: [task] },
      ],
      rested: [mails, { id: "veille", name: "Veille" }],
    },
    [{ id: "alfred", name: "Alfred" }, mails, jira, { id: "calme", name: "Calme" }],
    "Alfred",
  );
  expect(own.map((activity) => activity.id)).toEqual(["meeting:m1"]);
  expect(alfred.tasks.map((one) => one.activity)).toEqual(["meeting:m1"]);
  // Dans l’ordre du menu, même celui qui n’a rien fait ; puis ceux que la liste ne connaît pas.
  expect(agents.map((agent) => [agent.name, agent.tasks.map((one) => one.conversation)])).toEqual([
    ["Mails", ["c7"]],
    ["Jira", ["c9"]],
    ["Calme", []],
    ["Neuf", []],
    ["Veille", []],
  ]);
});

it("un agent en échec porte l’anneau rouge jusqu’à ce que l’échec soit vu ; Alfred jamais (AP-65)", async () => {
  roster = [{ id: "alfred", name: "Alfred", alerts: 1 }, { ...mails, alerts: 2 }, jira];
  activities = { activities: [], shown: true, workers: [], rested: [jira] };
  render(<PillWindow />);
  expect(await screen.findByRole("button", { name: "Mails, en échec" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Jira" })).toBeInTheDocument();
  expect(within(bottom()).queryByRole("button", { name: /en échec/ })).not.toBeInTheDocument();
});

it("tous les agents se montrent dès l’ouverture, dans l’ordre du menu, et aucun ne change de place (AP-98)", async () => {
  roster = [{ id: "alfred", name: "Alfred" }, mails, jira, { id: "calme", name: "Calme" }];
  // Rien en cours, et le réglage des activités d’Alfred éteint : ses agents sont là quand même.
  activities = { activities: [], shown: false };
  const user = userEvent.setup();
  render(<PillWindow />);
  const names = () =>
    within(top())
      .getAllByRole("button")
      .map((face) => face.getAttribute("aria-label"));
  await screen.findByRole("button", { name: "Calme" });
  expect(names()).toEqual(["Mails", "Jira", "Calme"]);
  act(() =>
    native.emit("pill:activities", { activities: [], shown: false, workers: [{ ...jira, tasks: [task] }], rested: [] }),
  );
  expect(names()).toEqual(["Mails", "Jira, au travail", "Calme"]);

  // Un agent au repos se choisit aussi : ses tâches, et son fil par « Ouvrir ».
  await user.click(screen.getByRole("button", { name: "Calme" }));
  expect(screen.getByText("Aucune tâche en cours")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /Ouvrir/ }));
  expect(sent("pill.open")).toEqual([{ conversation: "agent:calme" }]);

  // Barre masquée par son raccourci : les agents partent avec elle, et le choix s’oublie.
  act(() => native.emit("pill:state", { ...pill, hidden: true }));
  expect(screen.queryByRole("region", { name: "Agents" })).not.toBeInTheDocument();
  act(() => native.emit("pill:state", pill));
  expect(names()).toEqual(["Mails", "Jira, au travail", "Calme"]);
  expect(screen.queryByText("Aucune tâche en cours")).not.toBeInTheDocument();
});

it("la barre ne dit rien du travail d’un agent, un clic montre ses tâches (AP-58)", async () => {
  roster = [{ id: "alfred", name: "Alfred" }, mails, jira, { id: "calme", name: "Calme" }];
  activities = {
    activities: [],
    shown: true,
    workers: [{ ...mails, tasks: [task] }],
    rested: [{ id: "jira", name: "Jira" }],
  };
  const user = userEvent.setup();
  render(<PillWindow />);
  const busy = await screen.findByRole("button", { name: "Mails, au travail" });
  expect(await screen.findByRole("button", { name: "Jira" })).toBeInTheDocument();
  expect(within(top()).getAllByRole("button")).toHaveLength(3);
  expect(within(bottom()).getByRole("status", { name: "Je vous écoute dès que vous parlez" })).toBeInTheDocument();
  expect(within(bottom()).queryByText(/Mails/)).not.toBeInTheDocument();
  expect(bottom()).not.toHaveAttribute("data-working");

  await user.click(busy);
  const panel = screen.getByRole("region", { name: "Tâches de Mails" });
  expect(within(panel).getByText("Lire les 10 derniers mails")).toBeInTheDocument();
  expect(within(panel).getByText("Mail 6 sur 10")).toBeInTheDocument();
  await user.click(within(panel).getByRole("button", { name: "Arrêter" }));
  expect(sent("pill.activities.stopTask")).toEqual([{ conversation: "c7" }]);
  await user.click(within(panel).getByRole("button", { name: /Ouvrir/ }));
  expect(sent("pill.open")).toEqual([{ conversation: "agent:mails" }]);
  await user.click(busy);
  expect(panel).not.toBeInTheDocument();

  await user.click(screen.getByRole("button", { name: "Jira" }));
  expect(screen.getByText("Aucune tâche en cours")).toBeInTheDocument();
});

it("une tâche sans agent de métier s’ouvre par sa conversation", async () => {
  activities = { activities: [], shown: true, workers: [{ id: "worker", name: "Worker", tasks: [task] }] };
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.click(await screen.findByRole("button", { name: "Worker, au travail" }));
  await user.click(screen.getByRole("button", { name: /Ouvrir/ }));
  expect(sent("pill.open")).toEqual([{ conversation: "c7" }]);
});

it("l’anneau d’Alfred tourne quand il réfléchit ou travaille lui-même, et s’arrête quand un agent a pris la suite", async () => {
  const working: PillActivity = { ...reading, id: "w", kind: "working", label: "Alfred travaille", detail: undefined };
  activities = { activities: [working], shown: true, workers: [] };
  render(<PillWindow />);
  await waitFor(() => expect(bottom()).toHaveAttribute("data-working"));
  // « Alfred travaille » n’apprend rien : l’anneau le dit.
  expect(screen.queryByText("Alfred travaille")).not.toBeInTheDocument();
  act(() => native.emit("pill:activities", { activities: [], shown: true, workers: [{ ...mails, tasks: [task] }] }));
  await waitFor(() => expect(bottom()).not.toHaveAttribute("data-working"));
  act(() => native.emit("pill:state", { ...pill, phase: { kind: "thinking" } }));
  await waitFor(() => expect(bottom()).toHaveAttribute("data-working"));
});

it("posée en haut de l’écran, la pile s’inverse ; près d’un bord, la barre s’y aligne (AP-60)", async () => {
  const { container } = render(<PillWindow />);
  await screen.findByText("J’écoute la réunion");
  expect(container.querySelector('[data-grows="up"]')).not.toBeNull();
  act(() => native.emit("pill:state", { ...pill, below: true, width: 448, align: "end" }));
  expect(container.querySelector('[data-test="pastille"]')).toHaveClass("items-end");
  const pile = container.querySelector<HTMLElement>('[data-grows="down"]');
  expect(pile?.style.getPropertyValue("--float-w")).toBe("448px");
});

it("une liste d’agents lente ou en panne ne retient pas ceux qui travaillent", async () => {
  vi.spyOn(console, "warn").mockImplementation(() => undefined);
  for (const answer of ["never", new Error("cœur occupé")] as const) {
    roster = answer;
    activities = { activities: [], shown: true, workers: [{ ...mails, tasks: [task] }] };
    const { unmount } = render(<PillWindow />);
    const face = await screen.findByRole("button", { name: "Mails, au travail" });
    // L’icône de son métier vient avec lui, pas le robot par défaut.
    expect(face.querySelector(".lucide-mail")).not.toBeNull();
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

it("réglage éteint (shown faux) : la barre au repos ne montre pas ce que fait Alfred ; ses agents restent (AP-98)", async () => {
  activities = { activities: [listening], shown: false, workers: [{ ...mails, tasks: [task] }] };
  render(<PillWindow />);
  await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
  expect(bottom()).toHaveAttribute("data-state", "idle");
  expect(screen.queryByText("J’écoute la réunion")).not.toBeInTheDocument();
  expect(within(top()).getByRole("button", { name: "Mails, au travail" })).toBeInTheDocument();
});

it("Échap ferme les tâches ouvertes, jamais la barre ni l’activité ; au repos il ne fait rien (AP-69)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const face = await screen.findByRole("button", { name: "Tâches de Alfred" });
  await user.click(face);
  expect(screen.getByRole("region", { name: "Tâches de Alfred" })).toBeInTheDocument();
  face.focus();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region", { name: "Tâches de Alfred" })).not.toBeInTheDocument();
  calls = [];
  await user.keyboard("{Escape}");
  expect(within(bottom()).getByText("J’écoute la réunion")).toBeInTheDocument();
  expect(calls).toEqual([]);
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

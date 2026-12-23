/**
 * Qui travaille, dans la pastille (AP-58, AP-98, AP-103) : au survol, Alfred le dit ; ses agents tiennent sur une ligne à
 * côté de lui, avec « Arrêter ». Un clic montre le plan de l’un d’eux, un double clic ouvre l’application (AP-130). Un
 * arrêt refusé se dit, et un cœur qui ne répond jamais ne retient rien.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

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

import { newsOf, PLACE, pointAt, restOn, stacked } from "../../../tests/support/pillPlace";
import { invoke } from "../../lib/native";
import { type ActivitiesView, NO_ACTIVITIES, type PillActivity, type PillCard, useActivities } from "./activities";
import { CLOSED_VIEW, type PillView } from "./api";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";
import { teamOf } from "./team";
import { worksNow } from "./words";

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
  useActivities.setState({ view: NO_ACTIVITIES, roster: [] });
  roster = [];
  pill = { ...CLOSED_VIEW, shortcut: "Alt+Space" };
  activities = { activities: [listening, reading] };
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
    if (command === "pill.place") return PLACE;
    return pill;
  });
});

const pillRegion = () => screen.getByRole("region", { name: "Alfred" });
const line = () => screen.getByRole("group", { name: "Agents" });
const names = () =>
  within(line())
    .getAllByRole("button")
    .map((face) => face.getAttribute("aria-label"));

const sent = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);

const mails = { id: "mails", name: "Mails", icon: "mail" };
const jira = { id: "jira", name: "Jira", icon: "ticket" };
const calme = { id: "calme", name: "Calme" };
const task = {
  conversation: "c7",
  title: "Lire les 10 derniers mails",
  step: "Mail 6 sur 10",
  startedAt: NOW - 120_000,
};

it("ce qu’Alfred fait en arrière-plan ne prend pas de place : il le dit au survol", async () => {
  render(<PillWindow />);
  await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
  expect(pillRegion()).toHaveAttribute("data-state", "rest");
  act(() => native.emit("pill:state", { ...pill, hover: true }));
  expect(await screen.findByText("J’écoute la réunion")).toBeInTheDocument();
  act(() => native.emit("pill:activities", { activities: [reading] }));
  expect(await screen.findByText("Je lis les tickets du sprint · 12 sur 40")).toBeInTheDocument();
  // Un agent au travail passe devant ; plusieurs sont nommés.
  act(() => native.emit("pill:activities", { activities: [], workers: [{ ...mails, tasks: [task] }] }));
  expect(await screen.findByText("Mails Mail 6 sur 10")).toBeInTheDocument();
  act(() =>
    native.emit("pill:activities", {
      activities: [],
      workers: [
        { ...mails, tasks: [task] },
        { ...jira, tasks: [{ ...task, conversation: "c8" }] },
      ],
    }),
  );
  expect(await screen.findByText("Mails, Jira travaillent")).toBeInTheDocument();
});

it("le nom de l’agent se dit une seule fois, au survol comme sur la ligne (AP-103)", async () => {
  activities = { activities: [] };
  const user = userEvent.setup();
  render(<PillWindow />);
  await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
  act(() => native.emit("pill:state", { ...pill, hover: true }));
  const long = { id: "long", name: "Relecture des contrats du magasin" };
  const says = async (agent: PillCard, title: string, step: string, text: string) => {
    act(() =>
      native.emit("pill:activities", { activities: [], workers: [{ ...agent, tasks: [{ ...task, title, step }] }] }),
    );
    expect(await screen.findByText(text)).toBeInTheDocument();
  };
  await says(mails, "Mails, cherche le devis de Claire", "Mails travaille", "Mails cherche le devis de Claire");
  await says(mails, "Mails travaille", "Mails travaille", "Mails travaille");
  await says(mails, "Mails", "Mails travaille", "Mails travaille");
  // Un mot qui commence pareil n’est pas son nom.
  await says(mails, "Mailsoft à mettre à jour", "Mails travaille", "Mails Mailsoft à mettre à jour");
  // Un nom trop long pour l’étape : jamais « Alfred travaille » derrière lui.
  await says(long, "Lire le bail", "Alfred travaille", "Relecture des contrats du magasin Lire le bail");

  roster = [mails];
  act(() => {
    native.emit("pill:activities", {
      activities: [],
      workers: [{ ...mails, tasks: [{ ...task, title: "Mails : trie la boîte", step: "Mails travaille" }] }],
    });
    native.emit("pill:state", { ...pill, agents: true });
  });
  await pointAt(user, await screen.findByRole("button", { name: "Mails, au travail" }));
  await waitFor(() => expect(pillRegion()).toHaveTextContent(/Mails\s*trie la boîte/));
  expect(pillRegion()).not.toHaveTextContent(/Mails\W*Mails/);
});

it("tous les agents sont sur la ligne, dans l’ordre du menu, et aucun ne change de place (AP-98, AP-103)", async () => {
  roster = [{ id: "alfred", name: "Alfred" }, mails, jira, calme];
  activities = { activities: [] };
  pill = { ...pill, agents: true };
  const user = userEvent.setup();
  render(<PillWindow />);
  await screen.findByRole("button", { name: "Calme" });
  expect(names()).toEqual(["Mails", "Jira", "Calme"]);
  act(() => native.emit("pill:activities", { activities: [], workers: [{ ...jira, tasks: [task] }] }));
  await waitFor(() => expect(names()).toEqual(["Mails", "Jira, au travail", "Calme"]));
  // Un clic demande sa carte, même au repos. Un double clic ouvre son fil, dans l’application.
  await user.dblClick(screen.getByRole("button", { name: "Calme" }));
  expect(sent("pill.stack")).toEqual([{ action: "agent", id: "calme" }]);
  expect(sent("pill.open")).toEqual([{ conversation: "agent:calme" }]);
  // Refermée, la ligne rentre dans l’icône.
  act(() => native.emit("pill:state", { ...pill, agents: false }));
  await waitFor(() => expect(screen.queryByRole("group", { name: "Agents" })).not.toBeInTheDocument());
});

describe("chez lui dans la barre des tâches (AP-126)", () => {
  const HOME = { ...PLACE, x: 527, room: 369, width: 1920, home: { step: 39 } };
  const live = async () => {
    roster = [{ id: "alfred", name: "Alfred" }, mails, jira, calme];
    activities = { activities: [], workers: [{ ...jira, tasks: [task] }] };
    render(<PillWindow />);
    act(() => native.emit("pill:place", HOME));
    await screen.findByRole("button", { name: "Calme" });
  };

  it("au repos, lui et tous ses agents restent en ligne, et la fenêtre ne se cache pas", async () => {
    const user = userEvent.setup();
    await live();
    expect(pillRegion()).toHaveAttribute("data-state", "rest");
    expect(names()).toEqual(["Mails", "Jira, au travail", "Calme"]);
    expect(sent("pill.home").at(-1)).toEqual({ agents: 3 });
    await pointAt(user, screen.getByRole("button", { name: "Jira, au travail" }));
    await waitFor(() => expect(pillRegion()).toHaveTextContent(/Jira\s*Lire les 10 derniers mails|Mail 6 sur 10/));
    await user.click(screen.getByRole("button", { name: "Alfred" }));
    expect(sent("pill.icon")).toHaveLength(1);
    await user.pointer({ target: screen.getByRole("button", { name: "Alfred" }), keys: "[MouseRight]" });
    expect(sent("pill.menu")).toHaveLength(1);
    expect(sent("pill.rest")).toHaveLength(0);
  });

  it("un agent de plus se dit au cœur, qui refait sa place", async () => {
    await live();
    roster = [...(roster as PillCard[]), { id: "agenda", name: "Agenda" }];
    act(() =>
      native.emit("pill:activities", {
        activities: [],
        workers: [{ id: "agenda", name: "Agenda", tasks: [{ ...task, conversation: "c9" }] }],
      }),
    );
    await waitFor(() => expect(sent("pill.home").at(-1)).toEqual({ agents: 4 }));
  });

  it("quand il parle, ses agents rentrent ; puis ils reviennent", async () => {
    await live();
    act(() => native.emit("pill:state", { ...pill, phase: { kind: "reply", text: "C’est parti" } }));
    expect(await screen.findByText("C’est parti")).toBeInTheDocument();
    expect(line().querySelectorAll("[data-leaving]")).toHaveLength(3);
    act(() => native.emit("pill:state", pill));
    await waitFor(() => expect(line().querySelectorAll("[data-leaving]")).toHaveLength(0));
  });

  it("au survol, il ne parle que de lui", async () => {
    await live();
    // Jira travaille, et se montre déjà : Alfred ne le dit pas à sa place.
    act(() => native.emit("pill:state", { ...pill, hover: true }));
    expect(await screen.findByText("Je vous écoute dès que vous parlez")).toBeInTheDocument();
    const thinking = { phase: { kind: "thinking" }, thinks: true, plan: "2/3 · Écrire" };
    act(() => native.emit("pill:state", { ...pill, hover: true, ...thinking }));
    expect(await screen.findByText("2/3 · Écrire")).toBeInTheDocument();
  });

  it("de retour près de l’heure, ses agents rentrent dans l’icône", async () => {
    await live();
    act(() => native.emit("pill:place", PLACE));
    await waitFor(() => expect(screen.queryByRole("group", { name: "Agents" })).not.toBeInTheDocument());
    await waitFor(() => expect(sent("pill.rest").length).toBeGreaterThan(0));
  });
});

it("aucun agent n’est choisi à l’ouverture ; son nom suit la souris ou le clavier, et part avec eux", async () => {
  roster = [{ ...mails, alerts: 1 }, jira, calme];
  activities = { activities: [], workers: [{ ...jira, tasks: [task] }] };
  const user = userEvent.setup();
  render(<PillWindow />);
  await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
  const open = async () => {
    act(() => native.emit("pill:state", { ...pill, agents: true }));
    return screen.findByRole("button", { name: "Calme" });
  };
  const close = async () => {
    act(() => native.emit("pill:state", { ...pill, agents: false }));
    await waitFor(() => expect(screen.queryByRole("group", { name: "Agents" })).not.toBeInTheDocument());
  };
  // Un nom ne s’écrit que dans l’étiquette : les avatars ne portent qu’une icône.
  const said = () => pillRegion().textContent ?? "";

  // Au raccourci ou au clic, personne n’est nommé, même au travail ou en panne. La souris était déjà là, sans bouger.
  await restOn(user, await open());
  await restOn(user, screen.getByRole("button", { name: "Calme" }));
  expect(said()).not.toMatch(/Calme|Mails|Jira/);

  // Elle bouge : au repos, son nom seul. En panne, sa phrase.
  await pointAt(user, screen.getByRole("button", { name: "Calme" }));
  await waitFor(() => expect(said()).toMatch(/Calme$/));
  await pointAt(user, screen.getByRole("button", { name: "Mails, en échec" }));
  await waitFor(() => expect(said()).toMatch(/Mails n’a pas pu finir$/));

  // La fenêtre laisse passer les clics : le cœur dit que la souris est partie.
  act(() => native.emit("pill:pointer", { away: true }));
  await waitFor(() => expect(said()).not.toMatch(/Mails/));
  act(() => native.emit("pill:pointer", { away: false }));

  // Fermée sous la souris, elle se rouvre sans rien garder.
  await pointAt(user, screen.getByRole("button", { name: "Calme" }));
  await waitFor(() => expect(said()).toMatch(/Calme$/));
  await close();
  await open();
  expect(said()).not.toMatch(/Calme|Mails|Jira/);

  // Au clavier.
  await user.tab();
  for (let i = 0; i < 6 && !screen.getByRole("button", { name: "Jira, au travail" }).matches(":focus"); i++)
    await user.tab();
  await waitFor(() => expect(said()).toMatch(/Jira Mail 6 sur 10$/));
});

it("« Arrêter » arrête toutes les tâches de l’agent montré ; un refus se dit, et il reste", async () => {
  roster = [mails];
  const led: PillActivity = { ...reading, id: "a4", source: "Mails", open: { kind: "conversation", target: "c9" } };
  activities = { activities: [led], workers: [{ ...mails, tasks: [task] }] };
  pill = { ...pill, agents: true };
  const user = userEvent.setup();
  render(<PillWindow />);
  await pointAt(user, await screen.findByRole("button", { name: "Mails, au travail" }));
  await user.click(await screen.findByRole("button", { name: "Arrêter" }));
  await waitFor(() => expect(sent("pill.activities.stopTask")).toEqual([{ conversation: "c7" }]));
  expect(sent("pill.activities.stop")).toEqual([{ id: "a4" }]);

  stopAnswer = { stopped: false, message: "Cette tâche n’a pas pu être arrêtée d’ici." };
  await user.click(await screen.findByRole("button", { name: "Arrêter" }));
  expect(await screen.findByText("Cette tâche n’a pas pu être arrêtée d’ici.")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Fermer" }));
  expect(await screen.findByRole("button", { name: "Mails, au travail" })).toBeInTheDocument();
});

describe("la carte d’un agent (AP-130)", () => {
  const chosen = (agent: string, cards: PillView["cards"] = []) =>
    act(() => native.emit("pill:state", { ...pill, ...stacked(cards, { agent }) }));

  it("son plan suit son travail ; il s’arrête et s’ouvre de là, sans quitter la pastille", async () => {
    const plan = [
      { text: "Lire les mails", status: "completed" as const },
      { text: "Chercher le devis", status: "inProgress" as const },
      { text: "Préparer la réponse", status: "pending" as const },
    ];
    roster = [mails];
    activities = {
      activities: [],
      workers: [{ ...mails, tasks: [{ ...task, title: "Mails relève la boîte", plan }] }],
    };
    const user = userEvent.setup();
    render(<PillWindow />);
    await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
    chosen("mails", [newsOf({ title: "Une nouvelle" })]);
    const card = await screen.findByRole("article", { name: "Mails · relève la boîte" });
    const steps = () =>
      within(card)
        .getAllByRole("listitem")
        .map((step) => [step.textContent, step.getAttribute("data-step")]);
    expect(steps()).toEqual([
      ["Lire les mails", "done"],
      ["Chercher le devis", "current"],
      ["Préparer la réponse", "next"],
    ]);
    // Ce que l’agent déclare faire se lit sous l’étape en cours.
    const says = { ...reading, source: "Mails", label: "Lit le mail de Paul Morel", detail: undefined };
    const doing = [{ ...says, open: { kind: "conversation" as const, target: "c7" } }];
    act(() => native.emit("pill:activities", { ...(activities as ActivitiesView), activities: doing }));
    expect(steps()[1]).toEqual(["Chercher le devisLit le mail de Paul Morel", "current"]);
    // Sa carte prend la place de la pile, qui garde son compte.
    expect(screen.queryByRole("article", { name: /Une nouvelle/ })).not.toBeInTheDocument();

    await user.click(within(card).getByRole("button", { name: "Arrêter" }));
    await waitFor(() => expect(sent("pill.activities.stopTask")).toEqual([{ conversation: "c7" }]));
    await user.click(within(card).getByRole("button", { name: "Ouvrir la conversation" }));
    expect(sent("pill.open")).toEqual([{ conversation: "agent:mails" }]);
    await user.click(within(card).getByRole("button", { name: "Lui parler…" }));
    await user.type(within(card).getByRole("textbox", { name: "Répondre à Mails" }), "Passe à Paul{Enter}");
    await user.click(within(card).getByRole("button", { name: "Fermer" }));
    expect(sent("pill.stack")).toEqual([
      { action: "field" },
      { action: "tell", id: "agent:mails", text: "Passe à Paul" },
      { action: "agent", id: "mails" },
    ]);
  });

  it("au repos, il le dit ; parti de la liste, la pile revient", async () => {
    roster = [calme];
    activities = { activities: [] };
    render(<PillWindow />);
    await waitFor(() => expect(sent("pill.activities.state")).toHaveLength(1));
    chosen("calme");
    const card = await screen.findByRole("article", { name: "Calme" });
    expect(within(card).getByText("Rien en cours")).toBeInTheDocument();
    expect(within(card).queryByRole("button", { name: "Arrêter" })).not.toBeInTheDocument();
    chosen("parti", [newsOf({ title: "Une nouvelle" })]);
    expect(await screen.findByRole("article", { name: "Alfred. Une nouvelle" })).toBeInTheDocument();
  });

  it("dans la barre, le compte est sur son visage (AP-126)", async () => {
    render(<PillWindow />);
    const cards = Array.from({ length: 12 }, (_, index) => newsOf({ id: `news:${index}` }));
    act(() => {
      native.emit("pill:place", { ...PLACE, x: 527, room: 369, width: 1920, home: { step: 39 } });
      native.emit("pill:state", { ...pill, cards });
    });
    expect(await screen.findByText("9+")).toBeInTheDocument();
  });
});

it("une réunion écoutée par Alfred est sur la ligne : elle s’ouvre et s’arrête de là", async () => {
  activities = { activities: [listening] };
  pill = { ...pill, agents: true };
  const user = userEvent.setup();
  render(<PillWindow />);
  const face = await screen.findByRole("button", { name: /J’écoute la réunion/ });
  await user.dblClick(face);
  expect(sent("pill.activities.open")).toEqual([{ id: "meeting:m1" }]);
  await pointAt(user, face);
  await user.click(await screen.findByRole("button", { name: "Arrêter" }));
  await waitFor(() => expect(sent("pill.activities.stop")).toEqual([{ id: "meeting:m1" }]));
});

it("l’avatar d’un agent porte son logo, ou sa couleur (D-722)", async () => {
  const iconUrl = "data:image/svg+xml;base64,PHN2Zy8+";
  roster = [
    { ...mails, iconUrl },
    { ...jira, hue: "green" },
  ];
  activities = { activities: [] };
  pill = { ...pill, agents: true };
  render(<PillWindow />);
  expect((await screen.findByRole("button", { name: "Mails" })).querySelector("img")?.getAttribute("src")).toBe(
    iconUrl,
  );
  const green = await screen.findByRole("button", { name: "Jira" });
  expect(green.querySelector("img")).toBeNull();
  expect(green.outerHTML).toContain("--hue-green");
});

it("chaque agent a ses tâches, une fois ; ce que mène un agent n’est pas une activité d’Alfred", () => {
  const led: PillActivity = { ...reading, id: "a3", source: "Jira", open: { kind: "conversation", target: "c9" } };
  const same: PillActivity = { ...reading, id: "a4", source: "Mails", open: { kind: "conversation", target: "c7" } };
  const { own, agents, alfred } = teamOf(
    {
      activities: [led, same, listening],
      workers: [
        { id: "alfred", name: "Alfred", tasks: [] },
        { id: "neuf", name: "Neuf" },
        { ...mails, tasks: [task] },
      ],
    },
    [{ id: "alfred", name: "Alfred" }, mails, jira, calme],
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
  ]);
});

it("un agent en échec porte l’anneau rouge jusqu’à ce que l’échec soit vu ; Alfred jamais (AP-65)", async () => {
  roster = [{ id: "alfred", name: "Alfred", alerts: 1 }, { ...mails, alerts: 2 }, jira];
  activities = { activities: [], workers: [] };
  pill = { ...pill, agents: true };
  render(<PillWindow />);
  await screen.findByRole("button", { name: "Mails, en échec" });
  expect(names()).toEqual(["Mails, en échec", "Jira"]);
});

it("une tâche sans agent de métier s’ouvre par sa conversation", async () => {
  activities = { activities: [], workers: [{ id: "worker", name: "Worker", tasks: [task] }] };
  pill = { ...pill, agents: true };
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.dblClick(await screen.findByRole("button", { name: "Worker, au travail" }));
  expect(sent("pill.open")).toEqual([{ conversation: "c7" }]);
});

it("l’anneau tourne tant qu’Alfred travaille, et s’arrête quand il demande ou répond", () => {
  const nobody = teamOf({ activities: [] }, [mails], "Alfred");
  const busy = teamOf(
    { activities: [], workers: [{ id: "alfred", name: "Alfred", tasks: [task] }] },
    [mails],
    "Alfred",
  );
  const at = (patch: Partial<PillView>, team = nobody) => worksNow({ ...CLOSED_VIEW, ...patch }, team);
  expect(at({ phase: { kind: "thinking" }, thinks: true })).toBe(true);
  expect(at({ phase: { kind: "live", stage: "thinking" }, thinks: true })).toBe(true);
  // Laya lit la demande, fait un geste, ou un autre agent l’a : Alfred ne tourne pas (AP-120).
  expect(at({ phase: { kind: "thinking" }, thinks: false })).toBe(false);
  expect(at({ phase: { kind: "live", stage: "thinking" }, thinks: false })).toBe(false);
  expect(at({ phase: { kind: "meeting", stage: "searching" } })).toBe(true);
  expect(at({ hover: true }, busy)).toBe(true);
  expect(at({ agents: true }, busy)).toBe(true);
  expect(at({ hover: true })).toBe(false);
  expect(at({ phase: { kind: "reply", text: "Fait" } }, busy)).toBe(false);
  expect(at({ phase: { kind: "listening" } }, busy)).toBe(false);
});

it("Alfred confie et finit : son anneau s’arrête, celui de l’agent tourne ; l’agent rend compte, Alfred repart (AP-115)", async () => {
  const led = { ...mails, tasks: [task] };
  const own = { id: "alfred", name: "Alfred", tasks: [{ ...task, conversation: "fil" }] };
  // Un passage que personne ne mène encore n’est pas un travail d’Alfred.
  const passage: PillActivity = {
    ...reading,
    id: "p1",
    kind: "working",
    source: "Automatisations",
    open: { kind: "conversation", target: "auto-1" },
  };
  const at = (workers: object[], patch: Partial<PillView>) =>
    worksNow({ ...CLOSED_VIEW, ...patch }, teamOf({ activities: [passage], workers } as never, [mails], "Alfred"));
  const sent = { text: "Trie", agent: "Mails", told: false };
  for (const patch of [{ hover: true }, { agents: true }, { sent }]) {
    expect(at([own], patch)).toBe(true);
    expect(at([led], patch)).toBe(false);
    expect(at([led, own], patch)).toBe(true);
    // Un worker n’a pas de fiche : c’est le travail d’Alfred.
    expect(at([{ id: "worker", name: "Worker", tasks: [task] }], patch)).toBe(true);
  }
  activities = { activities: [], workers: [led] };
  pill = { ...pill, agents: true };
  render(<PillWindow />);
  expect(await screen.findByRole("button", { name: "Mails, au travail" })).toBeInTheDocument();
});

it("sans aucun agent, la ligne n’est pas vide : Alfred dit comment lui parler", async () => {
  activities = { activities: [] };
  pill = { ...pill, agents: true };
  render(<PillWindow />);
  expect(await screen.findByText("Je vous écoute dès que vous parlez")).toBeInTheDocument();
});

it("une liste d’agents lente ou en panne ne retient pas ceux qui travaillent", async () => {
  vi.spyOn(console, "warn").mockImplementation(() => undefined);
  pill = { ...pill, agents: true };
  for (const answer of ["never", new Error("cœur occupé")] as const) {
    roster = answer;
    activities = { activities: [], workers: [{ ...mails, tasks: [task] }] };
    const { unmount } = render(<PillWindow />);
    const face = await screen.findByRole("button", { name: "Mails, au travail" });
    // L’icône de son métier vient avec lui, pas le robot par défaut.
    expect(face.querySelector(".lucide-mail")).not.toBeNull();
    unmount();
  }
});

it("des activités qui ne répondent jamais, ou en panne, ne retiennent pas une question", async () => {
  vi.spyOn(console, "warn").mockImplementation(() => undefined);
  const question = {
    id: "q1",
    conversation: "c1",
    agent: "Alfred",
    question: "On ferme le ticket ?",
    items: [],
    choices: [],
    actions: [{ id: "yes", label: "Oui", primary: true }],
    askedAt: 1,
  };
  for (const answer of ["never", new Error("cœur injoignable")] as const) {
    activities = answer;
    const { unmount } = render(<PillWindow />);
    act(() => native.emit("pill:state", { ...pill, question }));
    expect(await screen.findByText("On ferme le ticket ?")).toBeInTheDocument();
    const cards: PillView["cards"] = [{ card: "question", question }];
    act(() => native.emit("pill:state", { ...pill, question, ...stacked(cards) }));
    expect(await screen.findByRole("article", { name: "Alfred. On ferme le ticket ?" })).toBeInTheDocument();
    unmount();
  }
});

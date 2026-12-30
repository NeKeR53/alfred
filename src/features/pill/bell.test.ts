/**
 * La cloche d’Alfred et la pile de la pastille (AP-130) : un seul nombre, celui du cœur. Lire ou retirer d’un côté le fait
 * de l’autre, une seule fois ; un cœur qui ne répond jamais ne retient pas la cloche.
 */
import { beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  handlers: new Map<string, ((payload: unknown) => void)[]>(),
  // Le cœur ne répond jamais à la première lecture : les événements suffisent.
  invoke: vi.fn(
    (command: string, _args?: unknown): Promise<unknown> =>
      command === "pill.state" ? new Promise(() => undefined) : Promise.resolve(null),
  ),
}));
vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  invoke: mocks.invoke,
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    mocks.handlers.set(name, [...(mocks.handlers.get(name) ?? []), handler]);
    return () => undefined;
  },
}));

import { newsOf } from "../../../tests/support/pillPlace";
import { useAppearanceStore } from "../../shell/appearance";
import { notify, useNotifications } from "../../shell/notifications";
import { notifications } from "../../shell/socle";
import { bindBell, bindBellCount, readInPill } from "./bell";
import { CLOSED_VIEW, type PillNotice, type PillQuestion } from "./core";
import { pillViewStore } from "./waiting";

bindBellCount();
bindBell();

// AP-167 : le nombre vient du cœur (`awaiting`), pas des cartes, qui portent aussi ce qui se retrouve.
const viewOf = (cards: PillNotice[]) => ({
  ...CLOSED_VIEW,
  cards,
  awaiting: cards.filter((notice) => notice.card === "question" || !notice.seen).length,
});
const show = (...cards: PillNotice[]) => {
  for (const handler of mocks.handlers.get("pill:state") ?? []) handler(viewOf(cards));
};
const ask = (id: string, patch: Partial<PillQuestion> = {}): PillNotice => ({
  card: "question",
  question: {
    id,
    conversation: "agent:builder",
    agent: "Builder",
    question: `Question ${id} ?`,
    items: [],
    choices: [],
    actions: [],
    askedAt: 1,
    ...patch,
  },
});
const stacks = () => mocks.invoke.mock.calls.flatMap(([command, args]) => (command === "pill.stack" ? [args] : []));
const unread = () => notifications.getItems().flatMap(({ read, title }) => (read ? [] : [title]));
const lineOf = (title: string) => notifications.getItems().find((item) => item.title === title)?.id ?? "";

beforeEach(() => {
  show();
  useNotifications.getState().clear();
  mocks.invoke.mockClear();
});

it("la cloche porte le nombre de cartes du cœur, pas celui de ses lignes", () => {
  notify({ title: "Message de l’application", quiet: true });
  show(ask("q1"), newsOf(), newsOf({ id: "news:2" }), { ...newsOf({ id: "news:3" }), seen: true } as PillNotice);
  expect(notifications.getWaiting()).toBe(3);
  show();
  expect(notifications.getWaiting()).toBe(0);
});

it("sans événement, ou après des événements perdus, le nombre vient de la lecture partagée ; ensuite, l’événement prime", () => {
  for (const lagged of mocks.handlers.get("events:lagged") ?? []) lagged(null);
  pillViewStore.set(viewOf([newsOf(), newsOf({ id: "news:2" })]));
  expect(notifications.getWaiting()).toBe(2);
  show(newsOf());
  pillViewStore.set({ ...CLOSED_VIEW, cards: [] });
  expect(notifications.getWaiting()).toBe(1);
  // Un événement sans vue ne casse rien : la lecture qui suit la donne.
  for (const changed of mocks.handlers.get("pill:state") ?? []) changed(null);
  pillViewStore.set({ ...CLOSED_VIEW });
  expect(notifications.getWaiting()).toBe(0);
});

it("une question a sa ligne, une fois ; « Voir » l’ouvre dans la pile ; répondue, sa ligne part (AP-182)", () => {
  show(ask("q2"), ask("q3"));
  show(ask("q2"), ask("q3"));
  expect(unread()).toEqual(["Question q2 ?", "Question q3 ?"]);
  notifications.runAction(lineOf("Question q3 ?"));
  expect(mocks.invoke).toHaveBeenCalledWith("pill.reveal", { question: "q3" });
  show(ask("q2"));
  // Retirée, pas marquée lue.
  expect(notifications.getItems().map(({ title }) => title)).toEqual(["Question q2 ?"]);
  expect(useNotifications.getState().items).toHaveLength(1);
  // C’est le cœur qui l’a dit : rien ne lui est redit.
  expect(stacks()).toEqual([]);
  expect(mocks.invoke).not.toHaveBeenCalledWith("pill.discard", expect.anything());
});

it("déjà lue, la ligne d’une question répondue part aussi (AP-182)", () => {
  show(ask("q9"));
  readInPill(["q9"]);
  expect(notifications.getItems()).toHaveLength(1);
  show();
  expect(notifications.getItems()).toEqual([]);
  expect(stacks()).toEqual([]);
});

it("une réponse qui part garde sa ligne et sa place ; un envoi manqué la laisse, la réussite la retire (AP-182)", () => {
  show(ask("q10"), ask("q11"));
  const before = notifications.getItems().map(({ id }) => id);
  // Elle n’est plus dans les cartes, mais elle attend encore.
  const leaving = () => {
    for (const handler of mocks.handlers.get("pill:state") ?? [])
      handler({ ...viewOf([ask("q11")]), asking: ["q10", "q11"] });
  };
  leaving();
  expect(unread()).toHaveLength(2);
  expect(notifications.getItems().map(({ id }) => id)).toEqual(before);
  show(ask("q10"), ask("q11"));
  expect(notifications.getItems().map(({ id }) => id)).toEqual(before);
  leaving();
  show(ask("q11"));
  expect(notifications.getItems().map(({ title }) => title)).toEqual(["Question q11 ?"]);
  expect(stacks()).toEqual([]);
});

it("une ligne d’accord écrite avant que la pastille la connaisse n’est pas effacée ; réglée ensuite, elle part (AP-182)", () => {
  notify({ title: "Builder demande un accord", quiet: true, card: "q12", persistent: true });
  show();
  expect(useNotifications.getState().items).toHaveLength(1);
  show(ask("q12", { approval: { id: "a12", detail: "", options: [] } }));
  show();
  expect(notifications.getItems()).toEqual([]);
  expect(stacks()).toEqual([]);
});

it("une carte d’accord garde la ligne de sa conversation", () => {
  show(ask("q4", { approval: { id: "a1", detail: "", options: [] } }));
  expect(notifications.getItems()).toEqual([]);
});

it("retirer une ligne ferme sa carte ; tout effacer vaut « Tout fermer »", () => {
  show(ask("q5"), ask("q6"), ask("q7"));
  notify({ title: "Relevé fait", quiet: true, card: "news:5", isPlain: true });
  notifications.remove(lineOf("Question q5 ?"));
  notifications.remove(lineOf("Relevé fait"));
  // AP-167 : retirer écarte la carte ; la lire seulement la garderait « à retrouver ».
  expect(stacks()).toEqual([
    { action: "discard", id: "q5" },
    { action: "discard", id: "news:5" },
  ]);
  mocks.invoke.mockClear();
  notifications.clear();
  expect(stacks()).toEqual([{ action: "closeAll" }]);
});

it("ouvrir la cloche lit les nouvelles simples ; un contenu et une question attendent leur geste", () => {
  show(ask("q8"));
  notify({ title: "Relevé fait", quiet: true, card: "news:8", isPlain: true });
  notify({ title: "Mail de Paul", quiet: true, card: "content:8" });
  notifications.markAllRead();
  expect(stacks()).toEqual([{ action: "read", ids: ["news:8"] }]);
});

it("lue dans la pastille, une nouvelle l’est dans la cloche, sans retour au cœur", () => {
  notify({ title: "Relevé fait", quiet: true, card: "news:9", isPlain: true });
  readInPill(["news:9", "news:inconnue"]);
  expect(unread()).toEqual([]);
  expect(stacks()).toEqual([]);
});

it("après une heure, une ligne qui n’attend rien quitte la cloche, lue ou non ; une question et une panne restent (AP-176)", () => {
  vi.useFakeTimers();
  try {
    notify({ title: "C’est fait", quiet: true, card: "news:1", isPlain: true });
    notify({ title: "Import fini", quiet: true });
    notify({ title: "Tri des mails arrêté", quiet: true, card: "news:2" });
    notify({ title: "Un agent attend", quiet: true, persistent: true });
    show(ask("q1"), newsOf({ id: "news:2", failed: true }), { ...newsOf({ id: "news:1" }), seen: true } as PillNotice);
    vi.advanceTimersByTime(59 * 60_000);
    window.dispatchEvent(new Event("focus"));
    expect(notifications.getItems()).toHaveLength(5);
    vi.advanceTimersByTime(2 * 60_000);
    // Il revient dans la fenêtre : aucune minuterie n’a tourné.
    window.dispatchEvent(new Event("focus"));
    expect(notifications.getItems().map(({ title }) => title)).toEqual([
      "Question q1 ?",
      "Un agent attend",
      "Tri des mails arrêté",
    ]);
    expect(useNotifications.getState().items).toHaveLength(3);
    // Partie d’elle-même : le cœur n’a rien à écarter.
    expect(stacks()).toEqual([]);
  } finally {
    vi.useRealTimers();
  }
});

it("une durée plus courte retire tout de suite ce qui l’a dépassée (AP-176)", async () => {
  vi.useFakeTimers();
  try {
    notify({ title: "Import fini", quiet: true });
    vi.advanceTimersByTime(40 * 60_000);
    notify({ title: "Export fini", quiet: true });
    expect(notifications.getItems()).toHaveLength(2);
    void useAppearanceStore.getState().setKeepMinutes(30);
    expect(notifications.getItems().map(({ title }) => title)).toEqual(["Export fini"]);
  } finally {
    void useAppearanceStore.getState().setKeepMinutes(60);
    vi.useRealTimers();
  }
});

/**
 * AP-183 : nulle part un signe de mise en forme. La barre garde le gras ; une carte, la cloche, la grande vue et la
 * notification du système n’en montrent aucun. La voix se vérifie dans le cœur (`inline_text.rs`, `reply.rs`).
 */
import { act, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  const handlers = new Map<string, Array<(payload: unknown) => void>>();
  return {
    handlers,
    system: [] as [string, string | undefined][],
    emit(name: string, payload: unknown) {
      for (const handler of handlers.get(name) ?? []) handler(payload);
    },
  };
});

vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  inTauri: false,
  // La première lecture de la pastille ne répond jamais : les événements suffisent.
  invoke: vi.fn((command: string) =>
    command === "pill.state" ? new Promise(() => undefined) : Promise.resolve(command === "ui.claim" || null),
  ),
  notifySystem: vi.fn((title: string, body?: string) => {
    native.system.push([title, body]);
    return Promise.resolve(true);
  }),
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    native.handlers.set(name, [...(native.handlers.get(name) ?? []), handler]);
    return () => undefined;
  },
}));

import { newsOf, PLACE, reportOf, stacked } from "../../../tests/support/pillPlace";
import { notifications } from "../../shell/socle";
import { bindAgentNotify } from "../agent/agentNotify";
import { NO_ACTIVITIES, useActivities } from "./activities";
import { CLOSED_VIEW, type PillNotice, type PillPhase, type PillView } from "./core";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";

const SIGNS = /\*\*|__|`|\]\(/;
/** Ce qui se lit à l’écran et ce qu’un lecteur d’écran dit. */
const shown = () => [
  document.body.textContent ?? "",
  ...[...document.querySelectorAll("[aria-label]")].map((one) => one.getAttribute("aria-label") ?? ""),
];
const clean = () => expect(shown().filter((text) => SIGNS.test(text))).toEqual([]);
const bold = () => [...document.querySelectorAll(".socle-cp-line .socle-cp-strong")].map((one) => one.textContent);

const show = (phase: PillPhase, extra: Partial<PillView> = {}) =>
  act(() => native.emit("pill:state", { ...CLOSED_VIEW, ...extra, phase }));

const question = {
  id: "q1",
  conversation: "agent:mails",
  agent: "Mails",
  question: "**Envoyer** la [réponse](https://exemple.fr) ?",
  subject: "Devis de `Paul`",
  items: [],
  choices: [{ id: "a", label: "**Oui**", description: "Le __mail__ part" }],
  actions: [{ id: "later", label: "`Plus tard`" }],
  askedAt: 1,
};

beforeEach(() => {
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
});

const MARKED = "**Charge à 80 % :** le réglage est en cours.";

it("la barre montre le gras, sans ses étoiles", async () => {
  render(<PillWindow />);
  await show({ kind: "reply", text: MARKED });
  await screen.findByRole("status");
  expect(screen.getByRole("status")).toHaveTextContent("Charge à 80 % : le réglage est en cours.");
  expect(bold()).toEqual(["Charge", "à", "80", "%", ":"]);
  clean();
});

it.each<[string, PillPhase, Partial<PillView>]>([
  ["la phrase dite", { kind: "report", ...reportOf({ say: "Le **budget** est `prêt`." }) }, {}],
  ["le début de la réponse", { kind: "report", ...reportOf({ text: "## Le **budget** est prêt" }) }, {}],
  ["une panne", { kind: "failed", message: "Le **relevé** a échoué : `ENOENT`" }, {}],
  ["la question", { kind: "closed" }, { question }],
  ["le geste confirmé", { kind: "confirmed", message: "**Envoyé** à Paul" }, {}],
  ["le geste fait", { kind: "closed" }, { done: { id: "d1", text: "**Envoyé** à Paul" } }],
  ["le survol", { kind: "closed" }, { hover: true, cards: [newsOf({ text: "**Trois** mails [lus](x)" })] }],
])("la barre, %s : aucun signe", async (_name, phase, extra) => {
  render(<PillWindow />);
  await show(phase, extra);
  await screen.findByRole("status");
  expect(bold().length).toBeGreaterThan(0);
  clean();
});

it.each<[string, PillNotice]>([
  ["une nouvelle", newsOf({ title: "**Relevé** fait", text: "Le **total** est `12`." })],
  ["une panne", newsOf({ failed: true, text: "**Échec** du `relevé`" })],
  ["une question", { card: "question", question }],
])("une carte de la liste, %s : aucun signe", async (_name, notice) => {
  render(<PillWindow />);
  const { cards, stack } = stacked([notice]);
  await show({ kind: "closed" }, { cards, ...(stack ? { stack } : {}) });
  await screen.findAllByRole("article");
  // Le contenu mis en forme arrive après, sans ses signes non plus.
  await waitFor(() => clean());
  expect(within(document.body).queryAllByText(SIGNS)).toEqual([]);
});

it("ce qui part tel quel se lit comme il partira", async () => {
  const letter = { kind: "send" as const, caption: "À **Paul**", body: "**Bonjour** Paul,\n- le devis" };
  render(<PillWindow />);
  const { cards, stack } = stacked([{ card: "question", question: { ...question, choices: [], sheet: letter } }]);
  await show({ kind: "closed" }, { cards, ...(stack ? { stack } : {}) });
  await screen.findAllByRole("article");
  expect(document.body).toHaveTextContent("**Bonjour** Paul, - le devis");
  expect(document.body).not.toHaveTextContent("**Paul**");
});

it("la cloche et la notification du système : aucun signe", async () => {
  bindAgentNotify();
  act(() => native.emit("pill:told", { title: "**3 mails**", body: "De `Paul`", failed: false, source: "Mails" }));
  act(() =>
    native.emit("agent:notify", {
      requestId: "r1",
      title: "**Fait**",
      body: "[Devis](https://exemple.fr) __prêt__",
      tone: "info",
      source: "Mails",
    }),
  );
  act(() => native.emit("pill:state", { ...CLOSED_VIEW, cards: [{ card: "question", question }] }));
  await waitFor(() => expect(native.system).toEqual([["Fait", "Devis prêt"]]));
  const lines = notifications.getItems().flatMap(({ title, description }) => [title, description ?? ""]);
  expect(lines).toContain("Envoyer la réponse ?");
  expect(lines.filter((line) => SIGNS.test(String(line)))).toEqual([]);
});

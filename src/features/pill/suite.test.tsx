/** La carte « suite » (AP-147) : cocher, « Faire les N », le compte rendu et ses gestes. */
import { render, screen, within } from "@testing-library/react";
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

import { newsOf, PLACE } from "../../../tests/support/pillPlace";
import { invoke } from "../../lib/native";
import { CLOSED_VIEW, type PillSuite, type PillView } from "./core";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";
import { useSuite } from "./suite";

const row = (id: string, text: string, checked: boolean) => ({
  id,
  text,
  detail: "",
  time: "12:31",
  lines: [
    { by: "Camille", text: `Passage ${id}` },
    { by: "Vous", text: "Oui." },
  ],
  checked,
});

const suite: PillSuite = {
  meeting: "m1",
  title: "Voyage à Lyon",
  createdAt: Date.UTC(2026, 11, 26, 9),
  durationMs: 62 * 60_000,
  people: ["Camille"],
  summary: "Vous partez jeudi matin à Lyon.",
  decisions: ["Départ jeudi matin."],
  actions: [{ owner: "Camille", task: "Réserver l’hôtel" }],
  rows: [row("p1", "Mettre le train dans l’agenda", true), row("p2", "Préparer un mail", false)],
};

let calls: { command: string; args: unknown }[];

beforeEach(() => {
  native.handlers.clear();
  usePill.setState({ view: CLOSED_VIEW, place: PLACE, error: null });
  useSuite.setState({ checked: {}, report: {}, mailed: {} });
  const view: PillView = {
    ...CLOSED_VIEW,
    cards: [newsOf({ conversation: "meeting:m1", text: "Je m’en occupe ?", suite })],
    stack: { list: false, keys: true },
  };
  calls = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "pill.place") return PLACE;
    if (command === "voice.muted") return { reason: null };
    return view;
  });
});

const sent = () => calls.filter(({ command }) => /^(meetings\.|pill\.(copy|open|stack))/.test(command));
const card = () => screen.findByRole("article", { name: /Voyage à Lyon/ });

it("le bouton suit les cases, et ne part qu’avec les lignes cochées", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const shown = within(await card());
  expect(shown.getByText("1 h 02, avec Camille")).toBeInTheDocument();
  const boxes = shown.getAllByRole("checkbox");
  expect(boxes.map((box) => (box as HTMLInputElement).checked)).toEqual([true, false]);
  await user.click(boxes[0] as HTMLElement);
  expect(shown.getByRole("button", { name: "Faire" })).toBeDisabled();
  await user.click(boxes[0] as HTMLElement);
  await user.click(boxes[1] as HTMLElement);
  await user.click(shown.getAllByRole("button", { name: "Voir ce passage, 12:31" })[0] as HTMLElement);
  expect(shown.getByText("Passage p1")).toBeInTheDocument();
  expect(shown.queryByText("Passage p2")).not.toBeInTheDocument();
  await user.click(shown.getByRole("button", { name: "Faire les 2" }));
  expect(sent()).toEqual([{ command: "meetings.followup.accept", args: { id: "m1", proposals: ["p1", "p2"] } }]);
});

it("« Compte rendu » : copier, envoyer une seule fois, voir le texte, revenir", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.click(within(await card()).getByRole("button", { name: "Compte rendu" }));
  const shown = within(await card());
  expect(shown.getByRole("region", { name: "Décidé" })).toHaveTextContent("Départ jeudi matin.");
  expect(shown.getByRole("region", { name: "À faire" })).toHaveTextContent("CamilleRéserver l’hôtel");
  await user.click(shown.getByRole("button", { name: "Copier" }));
  await user.click(shown.getByRole("button", { name: "Envoyer à Camille" }));
  expect(shown.getByRole("button", { name: "Envoyer à Camille" })).toBeDisabled();
  // AP-155 : le texte entier s’ouvre par l’icône de la carte, plus par une réponse.
  await user.click(shown.getByRole("button", { name: /^Ouvrir au centre/ }));
  await user.click(shown.getByRole("button", { name: "Retour" }));
  expect(within(await card()).getByRole("button", { name: "Faire" })).toBeInTheDocument();
  const [copy, mail, open] = sent();
  expect((copy?.args as { text: string } | undefined)?.text).toBe(
    "Voyage à Lyon\n\nVous partez jeudi matin à Lyon.\n\nDécidé\n- Départ jeudi matin.\n\nÀ faire\n- Camille : Réserver l’hôtel",
  );
  expect(mail).toEqual({ command: "meetings.followup.mail", args: { id: "m1" } });
  expect(open).toEqual({ command: "pill.open", args: { conversation: "meeting:m1" } });
  expect(sent()).toHaveLength(3);
});

it("la croix ferme la carte", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.click(within(await card()).getByRole("button", { name: "Fermer" }));
  expect(sent()).toEqual([{ command: "pill.stack", args: { action: "close", id: "news:1" } }]);
});

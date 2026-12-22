/**
 * Répondre en réunion dans la pastille (AP-13) : le cœur tient la recherche, l’agent, la voix et le micro de réunion ;
 * la fenêtre montre « Je cherche… », puis la carte (question repérée, réponse préparée, « Dire » et « Annuler »), la
 * voix et la fin. Un refus (micro de réunion absent, voix en panne) laisse la réponse lisible. Un cœur qui ne répond
 * jamais ne fige rien.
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
import { CLOSED_VIEW, type MeetingStage, type PillView } from "./api";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";

let calls: string[];
/** Le cœur ne répond jamais. */
let hang: boolean;

beforeEach(() => {
  native.handlers.clear();
  usePill.setState({ view: CLOSED_VIEW, error: null, levels: [], transcript: "", selected: null, speaking: false });
  calls = [];
  hang = false;
  vi.mocked(invoke).mockImplementation((command) => {
    calls.push(command);
    if (hang) return new Promise(() => undefined);
    return Promise.resolve(command === "pill.state" ? { ...CLOSED_VIEW, shortcut: "Alt+Space" } : null);
  });
});

const QUESTION = "Quand livre-t-on la version 2 ?";
const ANSWER = "Ici Alfred. La version 2 part jeudi, après la recette de mercredi. Les notes de version sont prêtes.";

const meeting = (
  stage: MeetingStage,
  extra: Partial<Extract<PillView["phase"], { kind: "meeting" }>> = {},
): PillView => ({
  ...CLOSED_VIEW,
  shortcut: "Alt+Space",
  phase: {
    kind: "meeting",
    stage,
    ...(stage === "ready" || stage === "speaking" || stage === "done" ? { question: QUESTION, answer: ANSWER } : {}),
    ...extra,
  },
});

const pill = () => screen.getByRole("region", { name: "Alfred" });

it("« Je cherche… » tout de suite, puis la carte avec la question et la réponse ; « Dire » la fait entendre", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", meeting("searching")));
  expect(await screen.findByText("Je cherche…")).toBeInTheDocument();
  expect(pill()).toHaveAttribute("data-state", "thinking");
  expect(screen.getByRole("button", { name: "Annuler" })).toBeInTheDocument();

  act(() => native.emit("pill:state", meeting("ready")));
  expect(await screen.findByText(QUESTION)).toBeInTheDocument();
  expect(screen.getByText(/Question en réunion/)).toBeInTheDocument();
  // La réponse préparée, nommée, en entier : rien n’est coupé.
  const prepared = screen.getByRole("group", { name: "Réponse préparée" });
  expect(within(prepared).getByText(ANSWER)).toBeInTheDocument();
  // Pas d’indice « Répondre à la voix » : la réponse se dit par « Dire ».
  expect(screen.queryByText("Répondre à la voix")).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Dire" }));
  expect(calls).toContain("pill.meeting.say");

  act(() => native.emit("pill:state", meeting("speaking")));
  expect(await screen.findByText("Alfred parle dans la réunion…")).toBeInTheDocument();
  expect(pill()).toHaveAttribute("data-state", "speaking");
  // La carte reste pendant la voix, sans « Dire » : on lit ce qu’Alfred dit.
  expect(within(screen.getByRole("group", { name: "Réponse préparée" })).getByText(ANSWER)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Dire" })).not.toBeInTheDocument();

  act(() => native.emit("pill:state", meeting("done")));
  expect(await screen.findByText("C’est dit dans la réunion.")).toBeInTheDocument();
  expect(screen.queryByRole("group", { name: "Réponse préparée" })).not.toBeInTheDocument();
  // La fenêtre ne fait rien parler elle-même : le cœur dit la réponse. Lire si la voix est coupée n’est pas parler.
  expect(calls.filter((command) => command.startsWith("voice.") && command !== "voice.muted")).toEqual([]);
});

it("« Annuler » marche à chaque étape, même pendant la voix", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  for (const stage of ["searching", "ready", "speaking"] as const) {
    act(() => native.emit("pill:state", meeting(stage)));
    const cancel = await screen.findAllByRole("button", { name: "Annuler" });
    await user.click(cancel[0] as HTMLElement);
  }
  expect(calls.filter((command) => command === "pill.meeting.cancel")).toHaveLength(3);
  expect(calls).not.toContain("pill.meeting.say");
});

it("Échap sur la carte annule tout", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", meeting("ready")));
  (await screen.findByRole("button", { name: "Dire" })).focus();
  await user.keyboard("{Escape}");
  expect(calls).toContain("pill.meeting.cancel");
  expect(calls).not.toContain("pill.dismiss");
});

it("un micro de réunion absent ou une voix en panne laisse la réponse lisible, avec la raison", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const reason =
    "Aucun micro de réunion : installez BlackHole (macOS) ou VB-Cable (Windows), puis choisissez-le dans Réglages › Voix › Micro de réunion.";
  act(() => native.emit("pill:state", meeting("ready", { message: reason })));
  expect(await screen.findByText(reason)).toBeInTheDocument();
  expect(within(screen.getByRole("group", { name: "Réponse préparée" })).getByText(ANSWER)).toBeInTheDocument();
  // « Dire » reste : un nouvel essai, une fois le micro branché.
  await user.click(screen.getByRole("button", { name: "Dire" }));
  expect(calls).toContain("pill.meeting.say");
});

it("rien à proposer : la raison, « Ouvrir » la conversation d’Alfred, « Fermer »", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() =>
    native.emit(
      "pill:state",
      meeting("failed", {
        message: "Alfred n’a pas trouvé de question à laquelle répondre dans la réunion.",
        conversation: "pastille-1",
      }),
    ),
  );
  expect(
    await screen.findByText("Alfred n’a pas trouvé de question à laquelle répondre dans la réunion."),
  ).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Ouvrir" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("pill.open", { conversation: "pastille-1" });
  await user.click(screen.getByRole("button", { name: "Fermer" }));
  expect(calls).toContain("pill.meeting.cancel");
});

it("une question d’agent attend derrière la carte de la réunion", async () => {
  render(<PillWindow />);
  act(() =>
    native.emit("pill:state", {
      ...meeting("ready"),
      question: {
        id: "q1",
        conversation: "c1",
        agent: "Builder",
        question: "Je publie le module ?",
        items: [],
        choices: [],
        actions: [{ id: "oui", label: "Oui" }],
        askedAt: 0,
      },
    }),
  );
  expect(await screen.findByText(QUESTION)).toBeInTheDocument();
  expect(screen.queryByText("Je publie le module ?")).not.toBeInTheDocument();
});

it("un cœur qui ne répond jamais ne fige ni la carte ni ses boutons", async () => {
  const user = userEvent.setup();
  hang = true;
  const started = performance.now();
  render(<PillWindow />);
  act(() => native.emit("pill:state", meeting("ready")));
  expect(await screen.findByText(QUESTION)).toBeInTheDocument();
  expect(performance.now() - started).toBeLessThan(1000);
  await user.click(screen.getByRole("button", { name: "Dire" }));
  await user.click(screen.getByRole("button", { name: "Annuler" }));
  expect(calls.filter((command) => command.startsWith("pill.meeting."))).toEqual([
    "pill.meeting.say",
    "pill.meeting.cancel",
  ]);
  expect(screen.getByRole("button", { name: "Dire" })).toBeEnabled();
  await waitFor(() => expect(screen.getByRole("button", { name: "Annuler" })).toBeEnabled());
});

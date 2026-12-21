/**
 * Affichage de la pastille : la fenêtre suit la largeur de son contenu, le plan se montre en direct, un texte long
 * passe en carte, le compte rendu paraît seul, et les agents au travail se voient au-dessus.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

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
import { NO_ACTIVITIES, type PillWorker, useActivities } from "./activities";
import { CLOSED_VIEW, type PillPhase, type PillView } from "./api";
import { cardText, fitsPill } from "./MessageSurface";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";

let calls: { command: string; args: unknown }[];
let hang: boolean;

beforeEach(() => {
  native.handlers.clear();
  usePill.setState({ view: CLOSED_VIEW, error: null, levels: [], transcript: "", selected: null, speaking: false });
  useActivities.setState({ view: NO_ACTIVITIES, levels: [], notice: null });
  calls = [];
  hang = false;
  vi.mocked(invoke).mockImplementation((command, args) => {
    calls.push({ command, args });
    if (hang) return new Promise(() => undefined);
    return Promise.resolve(command === "pill.state" ? CLOSED_VIEW : null);
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const sent = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);
const show = (phase: PillPhase, extra: Partial<PillView> = {}) =>
  act(() => native.emit("pill:state", { ...CLOSED_VIEW, ...extra, phase }));
const work = (workers: PillWorker[], label = "Alfred travaille") =>
  act(() =>
    native.emit("pill:activities", {
      activities: [{ id: "w1", kind: "working", label, source: "Alfred", startedAt: 1, stoppable: true }],
      shown: true,
      workers,
    }),
  );

const LONG =
  "Le ticket PROJ-12 est fermé, la caisse remarche et l’équipe du magasin a été prévenue par message. Le correctif part ce soir avec la version 4.2, et je regarderai demain matin que les ventes de la nuit sont bien remontées.";
const alfred = { id: "alfred", name: "Alfred" };
const builder = { id: "builder", name: "Builder" };

it("la fenêtre s’élargit après une petite pastille, même quand le bloc arrive sans rendu de la fenêtre", async () => {
  const resized = new Set<() => void>();
  const observed = new Set<Element>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        resized.add(callback);
      }
      observe(element: Element) {
        observed.add(element);
      }
      unobserve() {}
      disconnect() {}
    },
  );
  // jsdom ne mesure rien : la carte fait 640 px, une pastille 7 px par caractère, la colonne 60 px de haut.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const width =
      this.querySelector("button") && this.tagName === "SECTION" && this.getAttribute("data-state") === null ? 640 : 0;
    return { width: width || (this.textContent ?? "").length * 7, height: 60 } as DOMRect;
  });
  render(<PillWindow />);
  await work([alfred], "Je lis");
  await waitFor(() => expect(sent("pill.resize")).toHaveLength(1));
  const small = (sent("pill.resize")[0] as { width: number }).width;
  // Une ligne : libellé, durée et « Arrêter », bien moins que la carte.
  expect(small).toBeLessThan(300);
  // La pastille d’activité est entrée sans rendu de `PillWindow` : elle est suivie quand même.
  expect([...observed].some((element) => element.getAttribute("data-state") === "activity")).toBe(true);

  await show({ kind: "report", conversation: "c1", text: LONG });
  await waitFor(() => expect(sent("pill.resize").at(-1)).toEqual({ width: 640 + 32, height: 60 }));
  // Une mesure identique ne redemande rien au cœur.
  const count = sent("pill.resize").length;
  act(() => {
    for (const callback of resized) callback();
  });
  expect(sent("pill.resize")).toHaveLength(count);
});

it("pendant la réflexion, l’étape du plan remplace « Alfred réfléchit… » et avance en direct", async () => {
  render(<PillWindow />);
  await show({ kind: "thinking" });
  expect(await screen.findByText("Alfred réfléchit…")).toBeInTheDocument();
  await show({ kind: "thinking" }, { plan: "1/3 · Lire" });
  expect(await screen.findByText("1/3 · Lire")).toBeInTheDocument();
  expect(screen.queryByText("Alfred réfléchit…")).not.toBeInTheDocument();
  await show({ kind: "live", stage: "thinking", text: "Écris la page" }, { plan: "2/3 · Écrire la page" });
  expect(await screen.findByText("2/3 · Écrire la page")).toBeInTheDocument();
});

it("une réponse courte reste une pastille ; une longue passe en carte, sous la demande rappelée", async () => {
  render(<PillWindow />);
  await show({ kind: "reply", text: "Il est 18 h 42 à Tokyo." }, { asked: "Quelle heure à Tokyo ?" });
  expect(await screen.findByRole("region", { name: "Alfred" })).toHaveAttribute("data-state", "done");

  await show({ kind: "reply", text: LONG }, { asked: "Où en est PROJ-12 ?" });
  const card = await screen.findByRole("region", { name: "Où en est PROJ-12 ?" });
  expect(within(card).getByText(LONG)).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Alfred" })).not.toBeInTheDocument();
  expect(screen.queryByText("Répondre à la voix")).not.toBeInTheDocument();
  // Sans demande connue, la carte a son titre.
  await show({ kind: "reply", text: LONG });
  expect(await screen.findByRole("region", { name: "Voici ma réponse." })).toBeInTheDocument();
});

it("une erreur, un avis et la voix en continu suivent la même règle, avec leurs boutons", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await show({ kind: "failed", message: LONG, conversation: "c1" });
  const failed = await screen.findByRole("region", { name: "Je n’ai pas pu finir." });
  await user.click(within(failed).getByRole("button", { name: "Ouvrir" }));
  expect(sent("pill.open")).toEqual([{ conversation: "c1" }]);
  // Un seul « Fermer » : celui de la carte.
  await user.click(within(failed).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.dismiss")).toHaveLength(1);

  await show({ kind: "live", stage: "speaking", text: LONG }, { asked: "Où en est PROJ-12 ?" });
  const live = await screen.findByRole("region", { name: "Où en est PROJ-12 ?" });
  expect(within(live).getByText(LONG)).toBeInTheDocument();
  await user.click(within(live).getByRole("button", { name: "Arrêter la voix" }));
  await user.click(within(live).getByRole("button", { name: "Terminer" }));
  expect(sent("pill.live.silence")).toHaveLength(1);
  expect(sent("pill.live.stop")).toHaveLength(1);

  await show({ kind: "closed" });
  act(() => useActivities.setState({ notice: LONG }));
  const notice = await screen.findByRole("region", { name: "Je n’ai pas pu finir." });
  await user.click(within(notice).getByRole("button", { name: "Fermer" }));
  expect(useActivities.getState().notice).toBeNull();
});

it("mesure le texte en caractères ; au-delà de 300, ou en plusieurs lignes, le texte entier défile", () => {
  expect(fitsPill("é".repeat(200))).toBe(true);
  expect(fitsPill("é".repeat(201))).toBe(false);
  expect(fitsPill("deux\nlignes")).toBe(false);
  expect(cardText(LONG)).toEqual({ body: LONG });
  expect(cardText("mot ".repeat(200))).toHaveProperty("content");
  expect(cardText("deux\nlignes")).toHaveProperty("content");
});

it("le compte rendu paraît seul : « Ouvrir » sa conversation, « Fermer », et une question passe devant", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await work([alfred, builder]);
  await show({ kind: "report", conversation: "c9", text: "La page Builds est prête." });
  const report = await screen.findByRole("region", { name: "Le travail est fini." });
  expect(within(report).getByText("La page Builds est prête.")).toBeInTheDocument();
  expect(within(report).getByText(/Compte rendu/)).toBeInTheDocument();
  // Pas de pastille sous la carte ; ce qui tourne encore est au-dessus (AP-39).
  expect(screen.queryByRole("region", { name: "Alfred" })).not.toBeInTheDocument();
  const top = screen.getByRole("region", { name: "Agents" });
  expect(within(top).getByRole("button", { name: /^Alfred travaille/ })).toBeInTheDocument();
  expect(within(top).getByRole("button", { name: /^Builder/ })).toBeInTheDocument();
  await user.click(within(report).getByRole("button", { name: "Ouvrir" }));
  await user.click(within(report).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.open")).toEqual([{ conversation: "c9" }]);
  expect(sent("pill.dismiss")).toHaveLength(1);

  // Le résultat d’une automatisation : Alfred le porte, l’agent est nommé (AP-56).
  await show({
    kind: "report",
    conversation: "agent:mails",
    title: "Paul attend une réponse",
    text: "Le devis du portail.",
    agent: { id: "mails", name: "Mails" },
  });
  const told = await screen.findByRole("region", { name: "Paul attend une réponse" });
  expect(within(told).getByText("Mails · Compte rendu")).toBeInTheDocument();
  expect(told.querySelector(".lucide-concierge-bell")).not.toBeNull();

  // Un long compte rendu se lit entier dans la carte (AP-54).
  await show({ kind: "report", conversation: "c9", text: `Tes mails :\n\n- ${LONG}\n- Dernier mail` });
  expect(await screen.findByText("Dernier mail")).toBeInTheDocument();
  expect(screen.getByText(LONG)).toBeInTheDocument();

  await show(
    { kind: "report", conversation: "c9", text: "Prête." },
    {
      question: {
        id: "q1",
        conversation: "c1",
        agent: "Builder",
        question: "Je publie ?",
        items: [],
        choices: [{ id: "oui", label: "Oui" }],
        actions: [],
        askedAt: 1,
      },
    },
  );
  expect(await screen.findByRole("region", { name: "Je publie ?" })).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Le travail est fini." })).not.toBeInTheDocument();
});

it("les autres agents au travail se voient dans la pastille du haut, au repos comme pendant un échange", async () => {
  render(<PillWindow />);
  await work([alfred]);
  expect(await screen.findByText("Alfred travaille")).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Agents" })).not.toBeInTheDocument();

  await work([alfred, builder]);
  const top = await screen.findByRole("region", { name: "Agents" });
  expect(within(top).getByRole("button", { name: /^Builder/ })).toBeInTheDocument();
  // Au repos, l’activité d’Alfred est en bas : elle n’est pas répétée en haut.
  expect(within(top).queryByRole("button", { name: /^Alfred travaille/ })).not.toBeInTheDocument();
  expect(within(screen.getByRole("region", { name: "Alfred" })).getByText("Alfred travaille")).toBeInTheDocument();

  for (const kind of ["thinking", "listening"] as const) {
    await show({ kind });
    const busy = await screen.findByRole("region", { name: "Agents" });
    await waitFor(() => expect(within(busy).getByRole("button", { name: /^Alfred travaille/ })).toBeInTheDocument());
    expect(within(busy).getByRole("button", { name: /^Builder/ })).toBeInTheDocument();
  }
});

it("une question posée pendant la réflexion se montre seule, sans « Alfred réfléchit… » dessous", async () => {
  render(<PillWindow />);
  const question = {
    id: "q1",
    conversation: "c1",
    agent: "Alfred",
    question: "Quelle station ?",
    items: [],
    choices: [{ id: "fip", label: "FIP" }],
    actions: [],
    askedAt: 1,
  };
  await show({ kind: "thinking" }, { question });
  expect(await screen.findByRole("region", { name: "Quelle station ?" })).toBeInTheDocument();
  expect(screen.queryByText("Alfred réfléchit…")).not.toBeInTheDocument();
  // Répondu : la réflexion revient.
  await show({ kind: "thinking" });
  expect(await screen.findByText("Alfred réfléchit…")).toBeInTheDocument();
});

it("un cœur qui ne répond jamais ne fige ni la carte du compte rendu ni ses boutons", async () => {
  hang = true;
  const user = userEvent.setup();
  render(<PillWindow />);
  await show({ kind: "report", conversation: "c9", text: LONG });
  await user.click(await screen.findByRole("button", { name: "Ouvrir" }));
  await user.click(screen.getByRole("button", { name: "Fermer" }));
  expect(sent("pill.open")).toHaveLength(1);
  expect(sent("pill.dismiss")).toHaveLength(1);
  expect(screen.getByRole("button", { name: "Ouvrir" })).toBeEnabled();
});

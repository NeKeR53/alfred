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
  useActivities.setState({ view: NO_ACTIVITIES, notice: null });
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

it("la fenêtre prend la taille de son contenu, et ne redemande rien pour une mesure identique", async () => {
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
  expect(small).toBeLessThan(640);
  // La barre est suivie, dans le bloc qu’elle partage avec les agents (D-721) : sa largeur est celle de la barre.
  expect(
    [...observed].some(
      (element) =>
        element.querySelector('[data-state="idle"]') && element.parentElement === observed.values().next().value,
    ),
  ).toBe(true);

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
  // La réponse est au-dessus ; la barre du bas reste libre pour parler.
  const answer = await screen.findByRole("region", { name: "Réponse d’Alfred" });
  expect(within(answer).getByText("Il est 18 h 42 à Tokyo.")).toBeInTheDocument();
  const bar = screen.getByRole("region", { name: "Alfred" });
  expect(bar).toHaveAttribute("data-state", "idle");
  expect(answer.compareDocumentPosition(bar) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

  await show({ kind: "reply", text: LONG }, { asked: "Où en est PROJ-12 ?" });
  const card = await screen.findByRole("region", { name: "Où en est PROJ-12 ?" });
  expect(within(card).getByText(LONG)).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Réponse d’Alfred" })).not.toBeInTheDocument();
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
  expect(sent("pill.close")).toEqual([{ surface: "message" }]);
  expect(sent("pill.dismiss")).toHaveLength(0);

  await show({ kind: "live", stage: "speaking", text: LONG }, { asked: "Où en est PROJ-12 ?" });
  const live = await screen.findByRole("region", { name: "Où en est PROJ-12 ?" });
  expect(within(live).getByText(LONG)).toBeInTheDocument();
  await user.click(within(live).getByRole("button", { name: "Arrêter la voix" }));
  await user.click(screen.getByRole("button", { name: "Terminer" }));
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

it("un résultat court se lit comme une réponse ; celui d’un agent le nomme, et une question passe devant", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await work([alfred, builder]);
  await show({ kind: "report", conversation: "c9", text: "La page Builds est prête." });
  const report = await screen.findByRole("region", { name: "Réponse d’Alfred" });
  expect(within(report).getByText("La page Builds est prête.")).toBeInTheDocument();
  expect(screen.queryByText(/Compte rendu|Le travail est fini/)).not.toBeInTheDocument();
  // Celui qui travaille encore est là, entre la réponse et la barre.
  const top = screen.getByRole("region", { name: "Agents" });
  expect(within(top).getByRole("button", { name: /^Builder/ })).toBeInTheDocument();
  await user.click(within(report).getByRole("button", { name: "Ouvrir" }));
  await user.click(within(report).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.open")).toEqual([{ conversation: "c9" }]);
  expect(sent("pill.close")).toEqual([{ surface: "message" }]);
  expect(sent("pill.dismiss")).toHaveLength(0);

  // Le résultat d’une automatisation : Alfred le porte, l’agent est nommé (AP-56).
  await show({
    kind: "report",
    conversation: "agent:mails",
    title: "Paul attend une réponse",
    text: "Le devis du portail.",
    agent: { id: "mails", name: "Mails" },
  });
  const told = await screen.findByRole("region", { name: "Paul attend une réponse" });
  expect(within(told).getByText("Mails")).toBeInTheDocument();

  // Un travail en échec se montre comme une erreur, avec sa cause (AP-63).
  await show({
    kind: "report",
    conversation: "agent:mails",
    title: "L’automatisation « Relevé » a échoué",
    text: "Connexion à la messagerie refusée.",
    agent: { id: "mails", name: "Mails" },
    failed: true,
  });
  const broken = await screen.findByRole("region", { name: "L’automatisation « Relevé » a échoué" });
  expect(within(broken).getByText("Échec")).toBeInTheDocument();
  expect(await within(broken).findByText("Connexion à la messagerie refusée.")).toBeInTheDocument();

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
  expect(screen.queryByText("Prête.")).not.toBeInTheDocument();
});

it("les agents au travail se voient au repos comme pendant un échange, jamais dans la barre", async () => {
  render(<PillWindow />);
  await work([alfred]);
  expect(await screen.findByRole("region", { name: "Alfred" })).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Agents" })).not.toBeInTheDocument();
  await work([alfred, builder]);
  for (const kind of ["closed", "thinking", "listening"] as const) {
    await show({ kind });
    const top = await screen.findByRole("region", { name: "Agents" });
    expect(within(top).getAllByRole("button")).toHaveLength(1);
    expect(within(top).getByRole("button", { name: /^Builder/ })).toBeInTheDocument();
    expect(within(screen.getByRole("region", { name: "Alfred" })).queryByText(/Builder|travaille/)).toBeNull();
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
  expect(sent("pill.close")).toEqual([{ surface: "message" }]);
  expect(sent("pill.dismiss")).toHaveLength(0);
  expect(screen.getByRole("button", { name: "Ouvrir" })).toBeEnabled();
});

it("« Fermer » sur « Je n’ai rien entendu » ne ferme que le message : la barre reste", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await show({ kind: "failed", message: "Je n’ai rien entendu." });
  const message = await screen.findByRole("region", { name: "Réponse d’Alfred" });
  await user.click(within(message).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.close")).toEqual([{ surface: "message" }]);
  expect(sent("pill.dismiss")).toHaveLength(0);
  await show({ kind: "closed" });
  expect(screen.queryByText("Je n’ai rien entendu.")).not.toBeInTheDocument();
  expect(screen.getByRole("region", { name: "Alfred" })).toHaveAttribute("data-state", "idle");
});

it("fermer la carte d’une question garde la barre", async () => {
  const user = userEvent.setup();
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
  const card = await screen.findByRole("region", { name: "Quelle station ?" });
  await user.click(within(card).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.close")).toEqual([{ surface: "question" }]);
  expect(sent("pill.dismiss")).toHaveLength(0);
});

it("les mots de la demande restent ; « → Mails » dit qui l’a reçue, suit une correction, et manque dans le doute (AP-91)", async () => {
  render(<PillWindow />);
  const text = "Quand est mon prochain rendez-vous ?";
  const words = () => screen.queryByRole("region", { name: "Message pour Alfred" });
  const bar = () => screen.getByRole("region", { name: "Alfred" });

  // Sans certitude : les mots, sans flèche ; Alfred réfléchit.
  await show({ kind: "thinking" }, { sent: { text } });
  expect(within(words() as HTMLElement).getByText(text)).toBeInTheDocument();
  expect(words()).not.toHaveTextContent(/Confié à/);
  expect(bar()).toHaveAttribute("data-working");

  // Confiée seule : la flèche nomme l’agent, la barre d’Alfred se repose.
  await show({ kind: "closed" }, { sent: { text, agent: "Mails" } });
  expect(words()).toHaveTextContent("Confié à Mails");
  expect(bar()).toHaveAttribute("data-state", "idle");
  expect(bar()).not.toHaveAttribute("data-working");

  // Corrigée : la flèche suit.
  await show({ kind: "closed" }, { sent: { text, agent: "Agenda" } });
  expect(words()).toHaveTextContent("Confié à Agenda");
  expect(words()).not.toHaveTextContent("Mails");

  // La réponse, ou rien : les mots s’en vont.
  await show({ kind: "reply", text: "Demain à 9 h." });
  expect(words()).toBeNull();
  await show({ kind: "closed" });
  expect(words()).toBeNull();
});

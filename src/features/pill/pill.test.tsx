/**
 * Pastille et calque « Montre-moi » (AP-2 à AP-5) : ce que la fenêtre montre pour chaque état du cœur, la file des
 * questions, les touches 1 à 9, la réponse renvoyée au cœur, et une fenêtre qui s’affiche quand le cœur se tait.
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
import { CLOSED_VIEW, type PillQuestion, type PillView } from "./api";
import { markedBody, OverlayWindow } from "./OverlayWindow";
import { PillWindow, showTarget } from "./PillWindow";
import { levelOf, usePill } from "./store";

let view: PillView;
let calls: { command: string; args: unknown }[];

const question = (patch: Partial<PillQuestion> = {}): PillQuestion => ({
  id: "q1",
  conversation: "c1",
  agent: "Alfred",
  question: "Quel ticket traiter d’abord ?",
  items: [
    { id: "1", title: "PROJ-12 Panne de la caisse", detail: "Ouvert hier" },
    { id: "2", title: "PROJ-15 Mise à jour du site", status: { label: "Urgent", tone: "danger" } },
  ],
  choices: [],
  actions: [{ id: "go", label: "Lance-le", primary: true }],
  askedAt: 1,
  ...patch,
});

beforeEach(() => {
  native.handlers.clear();
  usePill.setState({ view: CLOSED_VIEW, error: null, levels: [], transcript: "", selected: null });
  view = { ...CLOSED_VIEW, shortcut: "Alt+Space" };
  calls = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "pill.state") return view;
    return view;
  });
});

/** Les lectures (état, taille, activités en arrière-plan, agents) ne sont pas des réponses. */
const READS = new Set(["pill.state", "pill.resize", "pill.activities.state", "roster.list"]);
const answers = () => calls.filter((call) => !READS.has(call.command));

it("la barre est là dès le démarrage, au repos ; elle prend l’état que le cœur annonce ensuite (AP-69)", async () => {
  render(<PillWindow />);
  // Sans attendre le cœur.
  const bar = screen.getByRole("region", { name: "Alfred" });
  expect(bar).toHaveAttribute("data-state", "idle");
  await waitFor(() => expect(calls.some((call) => call.command === "pill.state")).toBe(true));

  // Masquée par son raccourci, elle ne montre plus rien ; affichée, elle revient.
  act(() => native.emit("pill:state", { ...view, hidden: true }));
  expect(screen.queryByRole("region", { name: "Alfred" })).not.toBeInTheDocument();
  act(() => native.emit("pill:state", { ...view, hidden: false }));
  expect(screen.getByRole("region", { name: "Alfred" })).toHaveAttribute("data-state", "idle");

  act(() => native.emit("pill:state", { ...view, phase: { kind: "thinking" } }));
  expect(await screen.findByText("Alfred réfléchit…")).toBeInTheDocument();

  act(() => native.emit("pill:state", { ...view, phase: { kind: "reply", text: "Le ticket PROJ-12 est fermé." } }));
  expect(await screen.findByText("Le ticket PROJ-12 est fermé.")).toBeInTheDocument();
});

it("une fenêtre qui a perdu des événements relit l’état : elle ne reste pas sur « réfléchit » (AP-64)", async () => {
  render(<PillWindow />);
  act(() => native.emit("pill:state", { ...view, phase: { kind: "thinking" } }));
  expect(await screen.findByText("Alfred réfléchit…")).toBeInTheDocument();
  view = { ...view, phase: { kind: "listening" } };
  act(() => native.emit("events:lagged", { missed: 3 }));
  expect(await screen.findByRole("img", { name: "Écoute en cours" })).toBeInTheDocument();
  expect(screen.queryByText("Alfred réfléchit…")).not.toBeInTheDocument();
});

it("en dictée mains libres, « Envoyer » finit la dictée ; touche tenue, le bouton n’est pas là (AP-34)", async () => {
  const user = userEvent.setup();
  view = { ...view, shortcut: "Alt+D", phase: { kind: "listening" } };
  render(<PillWindow />);
  expect(await screen.findByRole("img", { name: "Écoute en cours" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Envoyer" })).not.toBeInTheDocument();
  act(() => native.emit("pill:state", { ...view, handsFree: true }));
  await user.click(await screen.findByRole("button", { name: "Envoyer" }));
  expect(answers().map((call) => call.command)).toEqual(["pill.send"]);
});

it("en dictée mains libres, « Écrire » passe à la saisie au clavier (AP-41)", async () => {
  const user = userEvent.setup();
  view = { ...view, phase: { kind: "listening" }, handsFree: true };
  render(<PillWindow />);
  await user.click(await screen.findByRole("button", { name: "Écrire" }));
  expect(answers().map((call) => call.command)).toEqual(["pill.talk"]);
});

it("en écoute, la pastille montre la transcription en direct et les niveaux du micro", async () => {
  view = { ...view, phase: { kind: "listening" } };
  render(<PillWindow />);
  expect(await screen.findByRole("img", { name: "Écoute en cours" })).toBeInTheDocument();
  act(() => {
    native.emit("voice:event", { type: "level", rms: 0.05 });
    native.emit("voice:event", { type: "partial", text: "Ferme le ticket" });
  });
  // Les mots se lisent au-dessus : la barre garde sa taille (AP-60).
  expect(await screen.findByText("Ferme le ticket")).toBeInTheDocument();
  expect(within(screen.getByRole("region", { name: "Alfred" })).queryByText("Ferme le ticket")).not.toBeInTheDocument();
  expect(usePill.getState().levels).toEqual([levelOf(0.05)]);
  // Une voix hors dictée (la page Agent) ne touche pas la pastille.
  act(() => native.emit("pill:state", { ...view, phase: { kind: "thinking" } }));
  act(() => native.emit("voice:event", { type: "partial", text: "autre chose" }));
  expect(usePill.getState().transcript).toBe("Ferme le ticket");
});

it("la carte montre la question, le nombre de questions en attente, et répond au clavier et au clic", async () => {
  view = { ...view, phase: { kind: "closed" }, question: question(), pending: 2 };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await screen.findByRole("region", { name: "Quel ticket traiter d’abord ?" });
  expect(within(card).getByText("PROJ-12 Panne de la caisse")).toBeInTheDocument();
  expect(within(card).getByText("Urgent")).toBeInTheDocument();
  expect(within(card).getByLabelText(/2 autres questions en attente/)).toBeInTheDocument();

  // Touche 2 : le deuxième élément est choisi, puis le bouton part avec lui.
  await user.click(within(card).getByText("PROJ-12 Panne de la caisse"));
  await user.keyboard("2");
  await waitFor(() => expect(usePill.getState().selected).toEqual({ question: "q1", item: "2" }));
  await user.click(within(card).getByRole("button", { name: "Lance-le" }));
  await waitFor(() =>
    expect(answers().at(-1)).toEqual({ command: "pill.answer", args: { question: "q1", action: "go", item: "2" } }),
  );
});

it("sans bouton, choisir un élément ou un choix est la réponse", async () => {
  view = {
    ...view,
    question: question({
      items: [],
      actions: [],
      choices: [
        { id: "oui", label: "Oui" },
        { id: "plus-tard", label: "Plus tard" },
      ],
      question: "Je relance la build ?",
    }),
  };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await screen.findByRole("region", { name: "Je relance la build ?" });
  await user.click(within(card).getByText("Oui"));
  await user.keyboard("2");
  await waitFor(() =>
    expect(
      answers()
        .filter((call) => call.command === "pill.answer")
        .map((call) => call.args),
    ).toEqual([
      { question: "q1", choice: "oui" },
      { question: "q1", choice: "plus-tard" },
    ]),
  );
});

it("« Montre-moi » attend l’élément qui a un contenu, puis ouvre le calque", async () => {
  const show = { label: "Courriel à Léa", body: "Bonjour Léa", action: { label: "Envoyer" } };
  view = {
    ...view,
    question: question({
      items: [
        { id: "1", title: "Réponse à Léa", show },
        { id: "2", title: "Réponse à Marc", show: { ...show, label: "Courriel à Marc", body: "Bonjour Marc" } },
      ],
      actions: [],
    }),
  };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await screen.findByRole("region", { name: "Quel ticket traiter d’abord ?" });
  const showMe = within(card).getByRole("button", { name: "Montre-moi" });
  // Deux contenus : il faut d’abord en choisir un.
  expect(showMe).toBeDisabled();
  await user.click(within(card).getByText("Réponse à Marc"));
  await waitFor(() => expect(showMe).toBeEnabled());
  await user.click(showMe);
  await waitFor(() => expect(answers().at(-1)).toEqual({ command: "pill.show", args: { question: "q1", item: "2" } }));
  expect(showTarget(view.question as PillQuestion, null)).toBeNull();
});

it("la carte d’accord d’Alfred se répond dans la pastille, ou ouvre la conversation", async () => {
  view = {
    ...view,
    question: question({
      question: "Écrire dans le module Tickets",
      items: [],
      actions: [],
      approval: {
        id: "a1",
        detail: "",
        options: [
          { id: "allow", kind: "allow" },
          { id: "always", kind: "allowAlways" },
          { id: "deny", kind: "deny" },
        ],
      },
    }),
  };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await screen.findByRole("region", { name: "Écrire dans le module Tickets" });
  expect(within(card).getByText(/Accord demandé/)).toBeInTheDocument();
  expect(within(card).getByRole("button", { name: "Refuser" })).toBeInTheDocument();
  // « Toujours ici » reste dans la conversation : trois boutons au plus dans la carte.
  expect(within(card).queryByRole("button", { name: "Toujours ici" })).not.toBeInTheDocument();
  await user.click(within(card).getByRole("button", { name: "Autoriser" }));
  await user.click(within(card).getByRole("button", { name: "Voir" }));
  await waitFor(() =>
    expect(answers().map((call) => [call.command, call.args])).toEqual([
      ["pill.answer", { question: "q1", action: "allow" }],
      ["pill.open", { conversation: "c1" }],
    ]),
  );
});

it("une action annulable montre « Annuler » ; l’annuler le dit au cœur", async () => {
  view = { ...view, phase: { kind: "confirmed", message: "Envoyé", undo: { id: "u1", expiresAt: Date.now() + 5000 } } };
  const user = userEvent.setup();
  render(<PillWindow />);
  expect(await screen.findByText("Envoyé")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /Annuler/ }));
  await waitFor(() => expect(answers().at(-1)).toEqual({ command: "pill.undo", args: { id: "u1" } }));
});

it("s’affiche tout de suite quand le cœur ne répond jamais, et dit une lecture impossible", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  const { container, unmount } = render(<PillWindow />);
  expect(container.querySelector('[data-test="pastille"]')).not.toBeNull();
  expect(performance.now() - started).toBeLessThan(1000);
  unmount();

  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "pill.state") throw new Error("cœur injoignable");
    return view;
  });
  render(<PillWindow />);
  expect(await screen.findByText("cœur injoignable")).toBeInTheDocument();
});

it("le calque montre le contenu, ses passages repris de la mémoire, et l’action demandée", async () => {
  const show = {
    label: "Courriel à Léa",
    fields: [{ label: "À", value: "lea@example.com" }],
    body: "Bonjour Léa,\nLa réunion est jeudi à 10 h.\nBonne journée",
    marks: [{ text: "jeudi à 10 h", source: "Agenda" }],
    sources: ["Agenda"],
    action: { label: "Envoyer" },
  };
  view = {
    ...view,
    question: question({ items: [{ id: "1", title: "Réponse à Léa", show }], actions: [] }),
    preview: { question: "q1", item: "1" },
  };
  const user = userEvent.setup();
  render(<OverlayWindow />);
  expect(await screen.findByText("lea@example.com")).toBeInTheDocument();
  expect(screen.getByText("jeudi à 10 h")).toBeInTheDocument();
  expect(screen.getByText("Envoyer ?")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Envoyer" }));
  await user.click(screen.getByRole("button", { name: "Modifier" }));
  await user.click(screen.getByRole("button", { name: "Annuler" }));
  await waitFor(() =>
    expect(answers().map((call) => call.args)).toEqual([
      { action: "approve" },
      { action: "change" },
      { action: "decline" },
    ]),
  );
});

it("le corps du calque garde ses lignes et surligne chaque passage une seule fois", () => {
  const lines = markedBody({
    label: "x",
    body: "Jeudi à 10 h.\n\nRappel : jeudi à 10 h.",
    marks: [{ text: "jeudi à 10 h" }],
  });
  expect(lines).toHaveLength(2);
  expect(lines[0]).toEqual(["Jeudi à 10 h."]);
  expect(lines[1]).toHaveLength(3);
});

it("un plan ou un ticket se lit mis en forme dans le calque, avec son propre bouton (AP-56)", async () => {
  const show = {
    label: "Plan",
    fields: [{ label: "Projet", value: "Portail" }],
    body: "## Étapes\n\n1. Lire les tickets\n2. Écrire la page",
    action: { label: "Valider" },
  };
  view = {
    ...CLOSED_VIEW,
    question: question({ items: [{ id: "1", title: "Plan", show }], actions: [] }),
    preview: { question: "q1", item: "1" },
  };
  render(<OverlayWindow />);
  expect(await screen.findAllByRole("listitem")).toHaveLength(2);
  expect(screen.getByRole("heading", { name: "Étapes" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Valider" })).toBeInTheDocument();
});

/** Une maquette à juger (AP-57), et la lecture de son image. */
function showMockup(path: string, read: () => Promise<unknown>) {
  const show = { label: "Maquette : Builds", body: "", image: path, action: { label: "Valider" } };
  view = {
    ...CLOSED_VIEW,
    question: question({ items: [{ id: "1", title: "Maquette : Builds", show }], actions: [] }),
    preview: { question: "q1", item: "1" },
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    return command === "files.readImage" ? read() : view;
  });
  render(<OverlayWindow />);
}

const PIXEL = "data:image/png;base64,iVBORw0KGgo=";

it("une maquette se montre en grand et se valide dans le calque (AP-57)", async () => {
  showMockup("/captures/capture-1.png", async () => ({ dataUrl: PIXEL }));
  expect(await screen.findByRole("img", { name: "Maquette : Builds" })).toHaveAttribute("src", PIXEL);
  expect(calls.find((call) => call.command === "files.readImage")?.args).toEqual({ path: "/captures/capture-1.png" });
  await userEvent.setup().click(screen.getByRole("button", { name: "Valider" }));
  expect(calls.at(-1)?.args).toEqual({ action: "approve" });
});

it("l’image ne répond jamais : le calque et ses boutons s’affichent quand même", async () => {
  showMockup("/captures/capture-2.png", () => new Promise(() => undefined));
  expect(await screen.findByRole("button", { name: "Valider" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "Modifier" })).toBeEnabled();
  expect(screen.queryByRole("img", { name: "Maquette : Builds" })).not.toBeInTheDocument();
});

it("l’image illisible se dit dans la feuille, et « Réessayer » la relit", async () => {
  let broken = true;
  showMockup("/captures/capture-3.png", async () => {
    if (broken) throw new Error("Image introuvable");
    return { dataUrl: PIXEL };
  });
  const retry = await screen.findByRole("button", { name: /Réessayer/ });
  expect(screen.getByRole("button", { name: "Valider" })).toBeEnabled();
  broken = false;
  await userEvent.setup().click(retry);
  expect(await screen.findByRole("img", { name: "Maquette : Builds" })).toHaveAttribute("src", PIXEL);
});

it("sans contenu à montrer, le calque ne montre rien", async () => {
  render(<OverlayWindow />);
  await waitFor(() => expect(calls.some((call) => call.command === "pill.state")).toBe(true));
  expect(screen.queryByRole("button", { name: "Modifier" })).not.toBeInTheDocument();
});

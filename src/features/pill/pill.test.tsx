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
  usePill.setState({ view: CLOSED_VIEW, error: null, levels: [], transcript: "", selected: null, muted: null });
  view = { ...CLOSED_VIEW, shortcut: "Alt+Space" };
  calls = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "pill.state") return view;
    if (command === "voice.muted") return { reason: null };
    return view;
  });
});

/** Les lectures (état, taille, activités en arrière-plan, agents) ne sont pas des réponses. */
const READS = new Set(["pill.state", "pill.resize", "pill.activities.state", "roster.list", "voice.muted"]);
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

it("la barre montre pourquoi Alfred se tait, et l’icône part avec la raison (AP-89)", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "voice.muted") return { reason: "mic" };
    return view;
  });
  render(<PillWindow />);
  // L’état lu au démarrage.
  const sign = await screen.findByRole("button", { name: "Je me tais : une autre app utilise le micro" });
  expect(screen.queryByText("Je me tais : une autre app utilise le micro")).toBeNull();
  await userEvent.click(sign);
  expect(screen.getByText("Je me tais : une autre app utilise le micro")).toBeVisible();
  // La raison change, puis disparaît : l’icône suit.
  act(() => native.emit("voice:muted", { reason: "sound" }));
  expect(screen.getByRole("button", { name: "Je me tais : du son sort des haut-parleurs" })).toBeInTheDocument();
  act(() => native.emit("voice:muted", { reason: null }));
  expect(screen.queryByRole("button", { name: /Je me tais/ })).toBeNull();
  expect(screen.queryByText(/Je me tais/)).toBeNull();
  expect(answers()).toEqual([]);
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

/** Les contenus d’une question, ouverts au centre. */
function showContents(items: PillQuestion["items"], more: Partial<PillQuestion> = {}) {
  view = {
    ...CLOSED_VIEW,
    question: question({ items, actions: [], ...more }),
    preview: { question: "q1", item: items[0]?.id ?? "" },
  };
}

const LETTER = {
  id: "1",
  title: "Mail de Léa",
  show: {
    label: "Réunion de jeudi",
    caption: "Léa Martin, 16:52",
    body: "Bonjour,\nLa réunion est jeudi à 10 h.",
    marks: [{ text: "jeudi à 10 h", source: "Agenda" }],
    sources: ["Agenda"],
  },
};
const REPLY = {
  id: "2",
  title: "Ta réponse",
  show: {
    label: "Re : Réunion de jeudi",
    fields: [{ label: "À", value: "lea@example.com" }],
    body: "C’est noté.",
    action: { label: "Envoyer" },
  },
};
const front = () =>
  [...document.querySelectorAll('[data-place="front"]')].map((sheet) => sheet.getAttribute("aria-label"));

it("un mail et sa réponse ont chacun leur fenêtre, côte à côte, sans aucun bouton (AP-90)", async () => {
  showContents([LETTER, REPLY], { together: true });
  render(<OverlayWindow />);
  const letter = await screen.findByRole("article", { name: "Réunion de jeudi" });
  expect(within(letter).getByText("Léa Martin, 16:52")).toBeInTheDocument();
  expect(within(letter).getByText("jeudi à 10 h").closest("mark")).not.toBeNull();
  expect(within(letter).getByText(/Agenda/, { selector: "p" })).toBeInTheDocument();
  const reply = screen.getByRole("article", { name: "Re : Réunion de jeudi" });
  expect(within(reply).getByText("À : lea@example.com")).toBeInTheDocument();
  expect(front()).toEqual(["Réunion de jeudi", "Re : Réunion de jeudi"]);
  expect(screen.queryByRole("button")).not.toBeInTheDocument();
  await userEvent.setup().keyboard("{Escape}");
  await waitFor(() => expect(answers().at(-1)).toEqual({ command: "pill.preview", args: { action: "close" } }));
});

it("sans « ensemble », les contenus se parcourent un par un aux flèches (AP-90, AP-92)", async () => {
  showContents([LETTER, REPLY, { ...LETTER, id: "3", show: { ...LETTER.show, label: "Autre mail" } }]);
  render(<OverlayWindow />);
  await screen.findByRole("article", { name: "Réunion de jeudi" });
  expect(front()).toEqual(["Réunion de jeudi"]);
  await userEvent.setup().keyboard("{ArrowRight}");
  await waitFor(() =>
    expect(answers().at(-1)).toEqual({ command: "pill.preview", args: { action: "front", item: "2" } }),
  );
});

it("une suite de 20 photos passe en présentation : « 1 / 20 », la bande des numéros, les images de la bande sont lues (AP-92)", async () => {
  const photos = Array.from({ length: 20 }, (_, index) => ({
    id: String(index + 1),
    title: `Photo ${index + 1}`,
    show: { label: `Photo ${index + 1}`, body: "", image: `/photos/${index + 1}.jpg` },
  }));
  showContents(photos);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    return command === "files.readImage" ? { dataUrl: PIXEL } : view;
  });
  render(<OverlayWindow />);
  expect(await screen.findByRole("figure", { name: "Photo 1" })).toBeInTheDocument();
  expect(screen.getByText("1 / 20")).toBeInTheDocument();
  expect(document.querySelectorAll(".socle-present-thumb")).toHaveLength(13);
  expect(screen.queryByRole("button")).not.toBeInTheDocument();
  await waitFor(() => expect(calls.filter((call) => call.command === "files.readImage")).toHaveLength(13));
  await userEvent.setup().keyboard("{End}");
  await waitFor(() =>
    expect(answers().at(-1)).toEqual({ command: "pill.preview", args: { action: "front", item: "20" } }),
  );
});

it("trois contenus à lire ensemble restent côte à côte ; quatre passent en présentation (AP-92)", async () => {
  const mail = (id: string) => ({ ...LETTER, id, show: { ...LETTER.show, label: `Mail ${id}` } });
  showContents([mail("1"), mail("2"), mail("3")], { together: true });
  const { unmount } = render(<OverlayWindow />);
  await screen.findByRole("article", { name: "Mail 1" });
  expect(document.querySelector('[data-arrangement="row"]')).not.toBeNull();
  unmount();
  showContents([mail("1"), mail("2"), mail("3"), mail("4")], { together: true });
  render(<OverlayWindow />);
  expect(await screen.findByText("1 / 4")).toBeInTheDocument();
  expect(screen.getByRole("article", { name: "Mail 1" })).toBeInTheDocument();
});

it("la pastille reste sous les contenus : ni carte ni bouton, seule la demande d’envoi se lit (AP-90)", async () => {
  showContents([LETTER, REPLY], { together: true, question: "Je l’envoie ?" });
  const { unmount } = render(<PillWindow />);
  expect(await screen.findByText("Je l’envoie ?")).toBeInTheDocument();
  expect(screen.getByRole("region", { name: "Alfred" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Montre-moi|Envoyer|Modifier|Annuler/ })).not.toBeInTheDocument();
  unmount();
  // Rien à envoyer : rien au-dessus de la barre.
  showContents([LETTER], { question: "Le mail de Léa." });
  render(<PillWindow />);
  await waitFor(() => expect(answers().length + calls.length).toBeGreaterThan(0));
  await screen.findByRole("region", { name: "Alfred" });
  expect(screen.queryByText("Le mail de Léa.")).not.toBeInTheDocument();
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

it("un plan ou un ticket se lit mis en forme dans le calque (AP-56)", async () => {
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

it("une maquette se montre en grand dans le calque (AP-57)", async () => {
  showMockup("/captures/capture-1.png", async () => ({ dataUrl: PIXEL }));
  expect(await screen.findByRole("img", { name: "Maquette : Builds" })).toHaveAttribute("src", PIXEL);
  expect(calls.find((call) => call.command === "files.readImage")?.args).toEqual({ path: "/captures/capture-1.png" });
});

it("l’image ne répond jamais : la fenêtre du contenu s’affiche quand même", async () => {
  showMockup("/captures/capture-2.png", () => new Promise(() => undefined));
  expect(await screen.findByRole("article", { name: "Maquette : Builds" })).toBeInTheDocument();
  expect(screen.queryByRole("img", { name: "Maquette : Builds" })).not.toBeInTheDocument();
});

it("l’image illisible se dit dans la feuille, et « Réessayer » la relit", async () => {
  let broken = true;
  showMockup("/captures/capture-3.png", async () => {
    if (broken) throw new Error("Image introuvable");
    return { dataUrl: PIXEL };
  });
  const retry = await screen.findByRole("button", { name: /Réessayer/ });
  broken = false;
  await userEvent.setup().click(retry);
  expect(await screen.findByRole("img", { name: "Maquette : Builds" })).toHaveAttribute("src", PIXEL);
});

it("sans contenu à montrer, le calque ne montre rien", async () => {
  render(<OverlayWindow />);
  await waitFor(() => expect(calls.some((call) => call.command === "pill.state")).toBe(true));
  expect(screen.queryByRole("article")).not.toBeInTheDocument();
});

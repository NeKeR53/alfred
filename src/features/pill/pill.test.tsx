/**
 * Pastille près de l’heure et calque « Montre-moi » (AP-2 à AP-5, AP-103) : ce que la fenêtre montre pour chaque état du
 * cœur, la file des questions, l’objet et son geste (AP-104), la réponse renvoyée au cœur, et un cœur qui se tait.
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

import { PLACE } from "../../../tests/support/pillPlace";
import { invoke } from "../../lib/native";
import { CLOSED_VIEW, type PillFile, type PillQuestion, type PillTale, type PillView } from "./api";
import { OverlayWindow } from "./OverlayWindow";
import { PillWindow } from "./PillWindow";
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
  view = { ...CLOSED_VIEW, shortcut: "Alt+Space" };
  calls = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "pill.state") return view;
    if (command === "pill.place") return PLACE;
    if (command === "voice.muted") return { reason: null };
    return view;
  });
});

/** Ce que la fenêtre lit (état, place, agents) et dit d’elle-même (zones, repos, accent) n’est pas une réponse. */
const READS = new Set([
  "pill.state",
  "pill.place",
  "pill.areas",
  "pill.rest",
  "pill.accent",
  "pill.drawn",
  "pill.home",
  "pill.activities.state",
  "roster.list",
  "voice.muted",
]);
const answers = () => calls.filter((call) => !READS.has(call.command));

const pill = () => screen.getByRole("region", { name: "Alfred" });

it("au repos, rien que l’icône ; la pastille prend l’état que le cœur annonce, puis se replie (AP-103)", async () => {
  render(<PillWindow />);
  await waitFor(() => expect(calls.some((call) => call.command === "pill.state")).toBe(true));
  expect(pill()).toHaveAttribute("data-state", "rest");
  expect(within(pill()).queryByRole("button")).not.toBeInTheDocument();

  act(() => native.emit("pill:state", { ...view, phase: { kind: "reply", text: "Le ticket PROJ-12 est fermé" } }));
  expect(await screen.findByText("Le ticket PROJ-12 est fermé")).toBeInTheDocument();
  // La souris n’agit que sur la pastille : ailleurs, les clics traversent la fenêtre.
  await waitFor(() => expect(calls.some((call) => call.command === "pill.areas")).toBe(true));

  // Il réfléchit : l’icône tourne sans la fenêtre, et le cœur la cache.
  calls = [];
  act(() => native.emit("pill:state", { ...view, phase: { kind: "thinking" } }));
  await waitFor(() => expect(calls.some((call) => call.command === "pill.rest")).toBe(true));
  expect(pill()).toHaveAttribute("data-state", "rest");
});

it("sans la place de l’icône, ou fenêtre encore cachée, rien ne se dessine ; la place arrive, le mot se déroule", async () => {
  usePill.setState({ place: null });
  view = { ...view, phase: { kind: "reply", text: "Le ticket PROJ-12 est fermé" } };
  vi.mocked(invoke).mockImplementation(async (command) => (command === "pill.state" ? view : null));
  render(<PillWindow />);
  await waitFor(() => expect(usePill.getState().view.phase.kind).toBe("reply"));
  expect(screen.queryByRole("region")).not.toBeInTheDocument();
  act(() => native.emit("pill:place", { ...PLACE, visible: false }));
  expect(pill()).toHaveAttribute("data-state", "rest");
  act(() => native.emit("pill:place", PLACE));
  expect(await screen.findByText("Le ticket PROJ-12 est fermé")).toBeInTheDocument();
});

it("au survol de l’icône, une phrase dit ce que fait Alfred ; un clic vaut un clic sur l’icône", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  act(() => native.emit("pill:state", { ...view, hover: true }));
  await user.click(await screen.findByText("Je vous écoute dès que vous parlez"));
  expect(answers().map((call) => call.command)).toEqual(["pill.icon"]);
  act(() =>
    native.emit("pill:state", {
      ...view,
      hover: true,
      phase: { kind: "thinking" },
      thinks: true,
      plan: "2/3 · Écrire",
    }),
  );
  expect(await screen.findByText("2/3 · Écrire")).toBeInTheDocument();
  // Une nouvelle attend dans l’icône : c’est elle qu’il dit.
  const news = { kind: "report", conversation: "agent:mails", text: "…", title: "Paul attend une réponse" } as const;
  act(() => native.emit("pill:state", { ...view, hover: true, news }));
  expect(await screen.findByText("Paul attend une réponse")).toBeInTheDocument();
});

it("une fenêtre qui a perdu des événements relit l’état : elle ne reste pas sur l’ancien (AP-64)", async () => {
  render(<PillWindow />);
  act(() => native.emit("pill:state", { ...view, phase: { kind: "reply", text: "Ancienne réponse" } }));
  expect(await screen.findByText("Ancienne réponse")).toBeInTheDocument();
  view = { ...view, phase: { kind: "listening" } };
  act(() => native.emit("events:lagged", { missed: 3 }));
  await waitFor(() => expect(pill()).toHaveAttribute("data-state", "listening"));
  expect(screen.getByText("Je vous écoute…")).toBeInTheDocument();
});

it("en dictée mains libres, « Envoyer » finit la dictée ; touche tenue, le bouton n’est pas là (AP-34)", async () => {
  const user = userEvent.setup();
  view = { ...view, shortcut: "Alt+D", phase: { kind: "listening" } };
  render(<PillWindow />);
  expect(await screen.findByText("Je vous écoute…")).toBeInTheDocument();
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

it("en écoute, la pastille montre la transcription en direct et la force de la voix", async () => {
  view = { ...view, phase: { kind: "listening" } };
  render(<PillWindow />);
  expect(await screen.findByText("Je vous écoute…")).toBeInTheDocument();
  act(() => {
    native.emit("voice:event", { type: "level", rms: 0.05 });
    native.emit("voice:event", { type: "partial", text: "Ferme le ticket" });
  });
  expect(await screen.findByText("Ferme le ticket")).toBeInTheDocument();
  expect(usePill.getState().level).toBe(levelOf(0.05));
  // Une voix hors dictée (la page Agent) ne touche pas la pastille.
  act(() => native.emit("pill:state", { ...view, phase: { kind: "thinking" } }));
  act(() => native.emit("voice:event", { type: "partial", text: "autre chose" }));
  expect(usePill.getState().transcript).toBe("Ferme le ticket");
});

it("à la saisie, Entrée envoie les mots au cœur", async () => {
  const user = userEvent.setup();
  view = { ...view, phase: { kind: "typing" } };
  render(<PillWindow />);
  await user.type(await screen.findByRole("textbox", { name: "Message pour Alfred" }), "Où en est PROJ-12 ?{Enter}");
  await waitFor(() => expect(answers()).toEqual([{ command: "pill.submit", args: { text: "Où en est PROJ-12 ?" } }]));
});

it("une voix à nommer : ses trois réponses, puis la saisie demande un nom (AP-114)", async () => {
  const user = userEvent.setup();
  view = {
    ...view,
    question: question({
      agent: "Alfred",
      context: "Claire l’appelle Paul à 12:03",
      question: "Qui est Locuteur 2 ?",
      items: [],
      actions: [
        { id: "yes", label: "C’est Paul", primary: true },
        { id: "play", label: "Réécouter" },
        { id: "other", label: "Autre nom" },
      ],
    }),
  };
  render(<PillWindow />);
  const card = await screen.findByRole("alertdialog", { name: /Qui est Locuteur 2/ });
  expect(within(card).getByText("Claire l’appelle Paul à 12:03")).toBeInTheDocument();
  for (const label of ["C’est Paul", "Réécouter", "Autre nom"])
    await user.click(within(card).getByRole("button", { name: label }));
  act(() => native.emit("pill:state", { ...view, phase: { kind: "typing", change: ["q1", "__name"] } }));
  await user.type(await screen.findByRole("textbox", { name: "Son nom" }), "Julie Roux{Enter}");
  await waitFor(() =>
    expect(answers()).toEqual([
      { command: "pill.answer", args: { question: "q1", action: "yes" } },
      { command: "pill.answer", args: { question: "q1", action: "play" } },
      { command: "pill.answer", args: { question: "q1", action: "other" } },
      { command: "pill.submit", args: { text: "Julie Roux" } },
    ]),
  );
});

it("la demande dit combien d’autres attendent ; prendre un élément est la réponse, un bouton aussi", async () => {
  view = { ...view, question: question(), pending: 2 };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await screen.findByRole("alertdialog", { name: /Quel ticket traiter d’abord/ });
  expect(within(card).getByText("2 autres questions attendent")).toBeInTheDocument();
  expect(within(card).getByText("Urgent")).toBeInTheDocument();
  await user.click(within(card).getByText("PROJ-15 Mise à jour du site"));
  await user.click(within(card).getByRole("button", { name: "Lance-le" }));
  expect(answers()).toEqual([
    { command: "pill.answer", args: { question: "q1", item: "2" } },
    { command: "pill.answer", args: { question: "q1", action: "go" } },
  ]);
});

it("sans élément, un choix est la réponse", async () => {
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
  await user.click(await screen.findByRole("button", { name: "Oui" }));
  expect(answers()).toEqual([{ command: "pill.answer", args: { question: "q1", choice: "oui" } }]);
});

it("un élément qui a un contenu se montre en grand au lieu de répondre", async () => {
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
  await user.click(await screen.findByText("Réponse à Marc"));
  expect(answers()).toEqual([{ command: "pill.show", args: { question: "q1", item: "2" } }]);
});

/** Une lettre à envoyer : l’objet dépasse de la bulle (AP-104). */
const letter = (irreversible = false): PillQuestion =>
  question({
    question: "J’envoie cette réponse ?",
    items: [
      {
        id: "1",
        title: "Réponse à Claire",
        show: { label: "Re : devis", body: "Bonjour Claire", action: { label: "Envoyer", irreversible } },
      },
    ],
    actions: [],
    sheet: { kind: "send", caption: "À Claire Fournier", body: "Bonjour Claire" },
  });

it("l’objet d’une demande s’ouvre en grand ; Alfred met « Envoyer », « Plus tard » et « Autre chose » (AP-104)", async () => {
  view = { ...view, question: letter() };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await screen.findByRole("alertdialog", { name: /J’envoie cette réponse/ });
  expect(within(card).getByText("À Claire Fournier")).toBeInTheDocument();
  // Un clic sur l’objet ou sur la question n’ouvre rien en grand (AP-125).
  await user.click(within(card).getByText("À Claire Fournier"));
  await user.click(within(card).getByText("J’envoie cette réponse ?"));
  expect(answers()).toEqual([]);
  // Le contenu est l’objet : il ne se répète pas en ligne.
  expect(within(card).queryByText("Réponse à Claire")).not.toBeInTheDocument();
  for (const name of ["Voir en grand", "Envoyer", "Plus tard", "Autre chose"])
    await user.click(within(card).getByRole("button", { name }));
  expect(answers()).toEqual([
    { command: "pill.show", args: { question: "q1", item: "1" } },
    { command: "pill.approve", args: { question: "q1", item: "1" } },
    { command: "pill.close", args: { surface: "question" } },
    { command: "pill.change", args: { question: "q1", item: "1" } },
  ]);
});

it("au oui, le geste joue sur l’objet, puis la phrase et « Annuler » ; refusé, l’objet revient avec la raison", async () => {
  view = { ...view, question: letter() };
  render(<PillWindow />);
  await screen.findByRole("alertdialog", { name: /J’envoie cette réponse/ });
  act(() =>
    native.emit("pill:state", {
      ...view,
      question: null,
      phase: { kind: "confirmed", message: "C’est parti", undo: { id: "q1", expiresAt: Date.now() + 5000 } },
    }),
  );
  expect(await screen.findByText("C’est parti")).toBeInTheDocument();
  // La lettre s’envole pendant ce temps, puis elle n’est plus là.
  expect(screen.getByText("À Claire Fournier")).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByText("À Claire Fournier")).not.toBeInTheDocument(), { timeout: 4000 });
  expect(screen.getByRole("button", { name: /Annuler/ })).toBeInTheDocument();
  act(() =>
    native.emit("pill:state", { ...view, question: letter(), phase: { kind: "failed", message: "Le serveur refuse" } }),
  );
  const card = await screen.findByRole("alertdialog", { name: /Le serveur refuse/ });
  expect(within(card).getByText("À Claire Fournier")).toBeInTheDocument();
});

it("une action préparée : la lettre attend l’envoi réel pour s’envoler", async () => {
  view = { ...view, question: letter() };
  render(<PillWindow />);
  await screen.findByRole("alertdialog", { name: /J’envoie cette réponse/ });
  const undo = { id: "q1", expiresAt: Date.now() + 5000, waits: true };
  act(() =>
    native.emit("pill:state", { ...view, question: null, phase: { kind: "confirmed", message: "Envoyer…", undo } }),
  );
  expect((await screen.findAllByText("Envoyer…")).length).toBeGreaterThan(0);
  expect(screen.getByRole("button", { name: /Annuler/ })).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByText("À Claire Fournier")).not.toBeInTheDocument());
  act(() =>
    native.emit("pill:state", {
      ...view,
      question: null,
      phase: { kind: "closed" },
      done: { id: "q1", text: "Envoyé à Claire" },
    }),
  );
  expect(await screen.findByText("Envoyé à Claire")).toBeInTheDocument();
  expect(screen.getByText("À Claire Fournier")).toBeInTheDocument();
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
  const card = await screen.findByRole("alertdialog", { name: "Écrire dans le module Tickets" });
  expect(within(card).getByRole("button", { name: "Refuser" })).toBeInTheDocument();
  // « Toujours ici » reste dans la conversation : trois réponses au plus.
  expect(within(card).queryByRole("button", { name: "Toujours ici" })).not.toBeInTheDocument();
  await user.click(within(card).getByRole("button", { name: "Autoriser" }));
  await user.click(within(card).getByRole("button", { name: "Voir" }));
  expect(answers()).toEqual([
    { command: "pill.answer", args: { question: "q1", action: "allow" } },
    { command: "pill.open", args: { conversation: "c1" } },
  ]);
});

it("une action annulable montre « Annuler » ; l’annuler le dit au cœur", async () => {
  view = {
    ...view,
    phase: { kind: "confirmed", message: "C’est parti", undo: { id: "u1", expiresAt: Date.now() + 5000 } },
  };
  const user = userEvent.setup();
  render(<PillWindow />);
  expect(await screen.findByText("C’est parti")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /Annuler/ }));
  expect(answers()).toEqual([{ command: "pill.undo", args: { id: "u1" } }]);
});

it("voix coupée : le visage est barré, et le survol dit pourquoi (AP-89)", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "voice.muted") return { reason: "mic" };
    return command === "pill.place" ? PLACE : view;
  });
  view = { ...view, hover: true };
  const { container } = render(<PillWindow />);
  // L’état lu au démarrage.
  expect(await screen.findByText("Je me tais : une autre app utilise le micro")).toBeInTheDocument();
  expect(container.querySelector("mask")).not.toBeNull();
  // La raison change, puis disparaît : la phrase suit.
  act(() => native.emit("voice:muted", { reason: "sound" }));
  expect(await screen.findByText("Je me tais : du son sort des haut-parleurs")).toBeInTheDocument();
  act(() => native.emit("voice:muted", { reason: null }));
  expect(await screen.findByText("Je vous écoute dès que vous parlez")).toBeInTheDocument();
  expect(container.querySelector("mask")).toBeNull();
  expect(answers()).toEqual([]);
});

it("un cœur qui ne répond jamais ne retient rien ; une lecture impossible se dit", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  const { unmount } = render(<PillWindow />);
  expect(pill()).toBeInTheDocument();
  expect(performance.now() - started).toBeLessThan(1000);
  unmount();

  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "pill.state") throw new Error("cœur injoignable");
    return command === "pill.place" ? PLACE : view;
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

it("une réponse à juger est seule au centre ; le mail d’origine tient sur une ligne et s’ouvre à côté (AP-124)", async () => {
  showContents([REPLY, LETTER], { together: true });
  render(<OverlayWindow />);
  const reply = await screen.findByRole("article", { name: "Re : Réunion de jeudi" });
  // Ce qui part se voit sans rien ouvrir.
  expect(within(reply).getByText("lea@example.com")).toBeInTheDocument();
  expect(await within(reply).findByText("C’est noté.")).toBeInTheDocument();
  expect(screen.queryByRole("article", { name: "Réunion de jeudi" })).not.toBeInTheDocument();
  await userEvent.setup().click(within(reply).getByRole("button", { name: /Léa Martin.*La réunion est jeudi.*16:52/ }));
  await waitFor(() =>
    expect(answers().at(-1)).toEqual({ command: "pill.preview", args: { action: "front", item: "1" } }),
  );
  await userEvent.setup().keyboard("{Escape}");
  await waitFor(() => expect(answers().at(-1)).toEqual({ command: "pill.preview", args: { action: "close" } }));
});

it("un mail reçu dit qui et quand, et surligne les passages repris avec leur source (AP-124)", async () => {
  showContents([LETTER]);
  render(<OverlayWindow />);
  const letter = await screen.findByRole("article", { name: "Réunion de jeudi" });
  expect(within(letter).getByText("Léa Martin")).toBeInTheDocument();
  expect(within(letter).getByText("16:52")).toBeInTheDocument();
  await waitFor(() => expect(within(letter).getByText("jeudi à 10 h").closest("mark")).not.toBeNull());
  expect(within(letter).getByText(/Agenda/, { selector: "p" })).toBeInTheDocument();
});

it("18 mails : la liste à gauche, un seul lu en entier ; un clic ou une flèche change de mail (AP-124)", async () => {
  const mails = Array.from({ length: 18 }, (_, index) => ({
    id: String(index + 1),
    title: `Mail ${index + 1}`,
    show: {
      label: `Objet ${index + 1}`,
      caption: `Paul Morel, 22 décembre à 10:${10 + index}`,
      fields: [{ label: "De", value: "Paul Morel <paul@example.com>" }],
      body: `Bonjour,\n\nVoici le point numéro ${index + 1}.\n\nPaul`,
    },
  }));
  showContents(mails);
  render(<OverlayWindow />);
  const list = await screen.findByRole("list", { name: "Contenus à lire" });
  expect(within(list).getAllByRole("button")).toHaveLength(18);
  expect(screen.getAllByRole("article")).toHaveLength(1);
  expect(within(list).getByRole("button", { current: true })).toHaveTextContent("Objet 1");
  await userEvent.setup().keyboard("{ArrowRight}");
  await waitFor(() =>
    expect(answers().at(-1)).toEqual({ command: "pill.preview", args: { action: "front", item: "2" } }),
  );
  await userEvent.setup().click(within(list).getByRole("button", { name: /Objet 12/ }));
  await waitFor(() =>
    expect(answers().at(-1)).toEqual({ command: "pill.preview", args: { action: "front", item: "12" } }),
  );
});

it("Alfred raconte : ses mots sous le contenu, l’avancée, la pause et la voix coupée (AP-129)", async () => {
  const told = "Côté coûts, la maçonnerie dépasse. Le reste tient.";
  showContents([
    { id: "1", title: "Coûts", show: { label: "Coûts", body: "| Lot | Écart |", say: [told] } },
    { id: "2", title: "Suite", show: { label: "Suite", body: "Rien d’autre." } },
  ]);
  const tale = (patch: object) => ({ text: told, said: 0, lasts: 3, state: "speaking", muted: false, ...patch });
  const preview = view.preview as NonNullable<PillView["preview"]>;
  view = { ...view, preview: { ...preview, tale: tale({}) as PillTale } };
  render(<OverlayWindow />);
  expect(await screen.findByText(told)).toBeInTheDocument();
  // Des textes aussi se présentent un à un, pour garder la place des mots.
  expect(screen.getByText("1 / 2")).toBeInTheDocument();
  expect(document.querySelectorAll(".socle-tale-progress")).toHaveLength(1);
  expect(screen.queryByRole("img", { name: "En pause" })).not.toBeInTheDocument();
  act(() =>
    usePill.setState({
      view: { ...view, preview: { ...preview, tale: tale({ state: "paused", muted: true }) as PillTale } },
    }),
  );
  expect(screen.getByRole("img", { name: "En pause" })).toBeInTheDocument();
  expect(screen.getByRole("img", { name: "Son coupé" })).toBeInTheDocument();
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
  expect(document.querySelectorAll(".socle-present-thumb:not([data-out])")).toHaveLength(13);
  // Aucun bouton pour avancer ; seulement les trois gestes du fichier.
  expect(screen.getAllByRole("button").map((button) => button.getAttribute("aria-label"))).toEqual([
    "Ouvrir avec l’application",
    "Montrer dans le dossier",
    "Copier le fichier",
  ]);
  await waitFor(() => expect(calls.filter((call) => call.command === "files.readImage")).toHaveLength(13));
  await userEvent.setup().keyboard("{End}");
  await waitFor(() =>
    expect(answers().at(-1)).toEqual({ command: "pill.preview", args: { action: "front", item: "20" } }),
  );
});

/** Un fichier montré tel quel ; `prepare` : la réponse du cœur (`viewer.rs`). */
const fileItem = (id: string, name: string, kind?: PillFile["kind"]) => ({
  id,
  title: name,
  show: { label: name, body: "", file: { path: `/Dossiers/${name}`, size: 4_200_000, ...(kind ? { kind } : {}) } },
});
function serveFiles(prepare: (item: string) => unknown) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command !== "pill.file") return view;
    return args?.gesture ? null : prepare(String(args?.item));
  });
}

it("un fichier qui ne répond jamais garde son cadre ; les autres s’ouvrent (AP-124)", async () => {
  showContents([fileItem("1", "Budget.xlsx", "sheet"), fileItem("2", "notes.txt", "text")]);
  serveFiles((item) => (item === "1" ? new Promise(() => undefined) : { text: "Trois points à revoir" }));
  render(<OverlayWindow />);
  expect(await screen.findByText("Budget.xlsx")).toBeInTheDocument();
  expect(screen.getByText("1 / 2")).toBeInTheDocument();
  expect(document.querySelector(".socle-present-box")).not.toBeNull();
  // Seul celui de devant se prépare.
  await waitFor(() => expect(calls.filter((call) => call.command === "pill.file")).toHaveLength(1));
  act(() => native.emit("pill:state", { ...view, preview: { question: "q1", item: "2" } }));
  expect(await screen.findByText("Trois points à revoir")).toBeInTheDocument();
});

it("un format inconnu ou un fichier qui ne s’ouvre pas a sa fiche, sa raison et ses gestes (AP-124)", async () => {
  showContents([fileItem("1", "Plan.dwg")]);
  serveFiles(() => ({}));
  const { unmount } = render(<OverlayWindow />);
  const card = await screen.findByRole("article", { name: "Plan.dwg" });
  expect(within(card).getByText("4,2 Mo")).toBeInTheDocument();
  await userEvent.setup().click(within(card).getByRole("button", { name: "Montrer dans le dossier" }));
  // La fenêtre nomme le contenu, jamais son chemin.
  expect(calls.filter((call) => call.command === "pill.file")).toEqual([
    { command: "pill.file", args: { question: "q1", item: "1", gesture: "reveal" } },
  ]);
  unmount();
  showContents([fileItem("1", "Contrat.docx", "word")]);
  serveFiles(() => Promise.reject(new Error("Ce fichier est protégé par un mot de passe.")));
  render(<OverlayWindow />);
  expect(await screen.findByText("Ce fichier est protégé par un mot de passe.")).toBeInTheDocument();
});

it("trois contenus à lire ensemble restent côte à côte ; quatre passent en liste (AP-124)", async () => {
  const mail = (id: string) => ({ ...LETTER, id, show: { ...LETTER.show, label: `Mail ${id}` } });
  showContents([mail("1"), mail("2"), mail("3")], { together: true });
  const { unmount } = render(<OverlayWindow />);
  await screen.findByRole("article", { name: "Mail 1" });
  expect(document.querySelector('[data-arrangement="row"]')).not.toBeNull();
  unmount();
  showContents([mail("1"), mail("2"), mail("3"), mail("4")], { together: true });
  render(<OverlayWindow />);
  const list = await screen.findByRole("list", { name: "Contenus à lire" });
  expect(within(list).getAllByRole("button")).toHaveLength(4);
  expect(screen.getByRole("article", { name: "Mail 1" })).toBeInTheDocument();
});

it("les contenus sont au centre : la pastille ne garde que la demande (AP-90)", async () => {
  showContents([LETTER, REPLY], { together: true, question: "Je l’envoie ?" });
  render(<PillWindow />);
  expect(await screen.findByText("Je l’envoie ?")).toBeInTheDocument();
  expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Envoyer|Autre chose|Plus tard/ })).not.toBeInTheDocument();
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
  // Son cadre et son nom se voient déjà.
  const figure = await screen.findByRole("figure", { name: "Maquette : Builds" });
  expect(within(figure).getByText("Maquette : Builds")).toBeInTheDocument();
  expect(figure.querySelector(".socle-present-box")).not.toBeNull();
  expect(screen.queryByRole("img", { name: "Maquette : Builds" })).not.toBeInTheDocument();
});

it("l’image illisible se dit dans la feuille, et « Réessayer » la relit", async () => {
  let broken = true;
  showMockup("/captures/capture-3.png", async () => {
    if (broken) throw new Error("Image introuvable");
    return { dataUrl: PIXEL };
  });
  const retry = await screen.findByRole("button", { name: /Réessayer/ });
  // Avec sa raison, qui part avec l’échec.
  expect(screen.getByText("Image introuvable")).toBeInTheDocument();
  broken = false;
  await userEvent.setup().click(retry);
  expect(await screen.findByRole("img", { name: "Maquette : Builds" })).toHaveAttribute("src", PIXEL);
});

it("le fond monte avec le contenu, et le contenu reste le temps de la fermeture (AP-124)", async () => {
  const drawn = () => calls.filter((call) => call.command === "pill.drawn").map((call) => call.args);
  render(<OverlayWindow />);
  await waitFor(() => expect(calls.some((call) => call.command === "pill.state")).toBe(true));
  expect(drawn()).toEqual([]);
  showContents([LETTER]);
  const shown = view;
  act(() => native.emit("pill:state", shown));
  const letter = await screen.findByRole("article", { name: "Réunion de jeudi" });
  await waitFor(() => expect(drawn()).toEqual([{ dark: false }]));
  // La fenêtre se ferme : la feuille s’efface sur place, au lieu de disparaître avant le fond.
  act(() => native.emit("pill:state", CLOSED_VIEW));
  expect(letter).toBeInTheDocument();
  expect(letter.closest("[data-leaving]")).not.toBeNull();
  // Rouverte pendant le fondu : le fond remonte.
  act(() => native.emit("pill:state", shown));
  expect(letter.closest("[data-leaving]")).toBeNull();
  await waitFor(() => expect(drawn()).toHaveLength(2));
});

it("sans contenu à montrer, le calque ne montre rien", async () => {
  render(<OverlayWindow />);
  await waitFor(() => expect(calls.some((call) => call.command === "pill.state")).toBe(true));
  expect(screen.queryByRole("article")).not.toBeInTheDocument();
});

/**
 * Pastille près de l’heure et calque « Montre-moi » (AP-2 à AP-5, AP-103) : ce que la fenêtre montre pour chaque état du
 * cœur, une question et sa carte dans la pile (AP-130), le geste de son objet (AP-104), la réponse renvoyée au cœur, et
 * un cœur qui se tait.
 */
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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

import { asked, newsOf, PLACE, reportOf, stacked } from "../../../tests/support/pillPlace";
import { levelOf } from "../../lib/level";
import { invoke } from "../../lib/native";
import { CLOSED_VIEW, type PillFile, type PillQuestion, type PillTale, type PillView } from "./core";
import { keepLocalLinks } from "./LongText";
import { OverlayWindow } from "./OverlayWindow";
import { openLink } from "./openLink";
import { PillWindow } from "./PillWindow";
import { placeOf } from "./reading/veil";
import { usePill } from "./store";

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
  "pill.undrawn",
  "pill.home",
  "pill.activities.state",
  "roster.list",
  "voice.muted",
]);
const answers = () => calls.filter((call) => !READS.has(call.command));

const pill = () => screen.getByRole("region", { name: "Alfred" });
const findCard = (name: RegExp) => screen.findByRole("article", { name });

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
  const cards = [newsOf({ conversation: "agent:mails", text: "…", title: "Paul attend une réponse" })];
  act(() => native.emit("pill:state", { ...view, hover: true, cards }));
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
  // Deux fois dans la page : à l’écran, et pour le lecteur d’écran, qui ne lit que les mots nouveaux (D-893).
  expect((await screen.findAllByText("Ferme le ticket")).length).toBeGreaterThan(0);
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
    ...asked(
      question({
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
    ),
  };
  render(<PillWindow />);
  const card = await findCard(/Claire l’appelle Paul à 12:03. Qui est Locuteur 2/);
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

it("une question se dit en une phrase et compte ; un clic ouvre la pile (AP-130)", async () => {
  view = { ...view, question: question({ agent: "Builder" }), cards: [{ card: "question", question: question() }] };
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.click(await screen.findByText("Builder Quel ticket traiter d’abord ?"));
  expect(screen.queryByRole("article")).not.toBeInTheDocument();
  expect(answers()).toEqual([{ command: "pill.read", args: undefined }]);
});

it("la pile dit son rang ; prendre un élément est la réponse, un bouton aussi", async () => {
  view = { ...view, ...asked(question()) };
  view.cards = [...view.cards, newsOf({ text: "Fait" }), newsOf({ id: "news:2", text: "Fait aussi" })];
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await findCard(/Quel ticket traiter d’abord/);
  expect(within(card).getByText("Urgent")).toBeInTheDocument();
  await user.click(within(card).getByText("PROJ-15 Mise à jour du site"));
  // Avec des lignes à choisir, le bouton est la ligne suivante de la même liste : il a sa lettre (AP-155).
  await user.click(within(card).getByRole("button", { name: "Option C : Lance-le" }));
  await user.click(screen.getByRole("button", { name: "Suivante" }));
  await user.click(screen.getByRole("button", { name: "1 sur 3, Voir la liste" }));
  await user.click(screen.getByRole("button", { name: "Tout fermer" }));
  expect(answers()).toEqual([
    { command: "pill.answer", args: { question: "q1", item: "2" } },
    { command: "pill.answer", args: { question: "q1", action: "go" } },
    { command: "pill.stack", args: { action: "front", id: "news:1" } },
    { command: "pill.stack", args: { action: "list", open: true } },
    { command: "pill.stack", args: { action: "closeAll" } },
  ]);
});

it("deux réponses courtes sont des boutons ; de longs choix, des lignes", async () => {
  const choices = [
    { id: "oui", label: "Oui" },
    { id: "plus-tard", label: "Plus tard" },
  ];
  const ask = question({ items: [], actions: [], choices, question: "Je relance la build ?" });
  view = { ...view, ...asked(ask) };
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.click(await screen.findByRole("button", { name: "Oui" }));
  const long = [{ id: "nuit", label: "Cette nuit", description: "Quand personne ne travaille" }, ...choices];
  act(() => native.emit("pill:state", { ...view, ...asked({ ...ask, id: "q2", choices: long }) }));
  await user.click(await screen.findByText("Quand personne ne travaille"));
  expect(answers()).toEqual([
    { command: "pill.answer", args: { question: "q1", choice: "oui" } },
    { command: "pill.answer", args: { question: "q2", choice: "nuit" } },
  ]);
});

it("« Répondre… » ouvre un champ dans la carte : ses mots partent à l’agent (AP-130)", async () => {
  view = { ...view, ...asked(question({ items: [], question: "Quelle version je livre ?" })) };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await findCard(/Quelle version je livre/);
  await user.click(within(card).getByRole("button", { name: "Répondre…" }));
  await user.type(within(card).getByRole("textbox", { name: "Répondre à Quelle version je livre ?" }), "La 4.2{Enter}");
  expect(answers()).toEqual([
    { command: "pill.stack", args: { action: "field" } },
    { command: "pill.answer", args: { question: "q1", text: "La 4.2" } },
  ]);
});

// AP-163 : le titre de la ligne est le lien de ce contenu ; l’icône n’ouvre jamais un contenu.
it("un élément qui a un contenu s’ouvre par le lien de son titre", async () => {
  const show = { label: "Courriel à Léa", body: "Bonjour Léa", action: { label: "Envoyer" } };
  view = {
    ...view,
    ...asked(
      question({
        items: [
          { id: "1", title: "Réponse à Léa", show },
          { id: "2", title: "Réponse à Marc", show: { ...show, label: "Courriel à Marc", body: "Bonjour Marc" } },
        ],
        actions: [],
      }),
    ),
  };
  const user = userEvent.setup();
  render(<PillWindow />);
  await user.click(await screen.findByRole("button", { name: "Réponse à Marc" }));
  expect(answers()).toEqual([{ command: "pill.show", args: { question: "q1", item: "2" } }]);
  expect(screen.queryByRole("button", { name: /^Ouvrir au centre/ })).not.toBeInTheDocument();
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

it("une lettre se lit dans sa carte ; Alfred met « Envoyer » et « Ajouter une note » (AP-104, AP-145)", async () => {
  view = { ...view, ...asked(letter()) };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await findCard(/J’envoie cette réponse/);
  // À qui, et quoi. Un clic sur la carte n’ouvre rien (AP-125).
  await user.click(within(card).getByText("À Claire Fournier"));
  await user.click(within(card).getByText("Bonjour Claire"));
  await user.click(within(card).getByText("J’envoie cette réponse ?"));
  expect(answers()).toEqual([]);
  await user.click(within(card).getByRole("button", { name: "mail" }));
  await user.click(within(card).getByRole("button", { name: "Envoyer" }));
  await user.click(within(card).getByRole("button", { name: "Ajouter une note" }));
  await user.type(within(card).getByRole("textbox"), "Plus court{Enter}");
  await user.click(within(card).getByRole("button", { name: "Fermer" }));
  expect(answers()).toEqual([
    { command: "pill.show", args: { question: "q1", item: "1" } },
    { command: "pill.approve", args: { question: "q1", item: "1" } },
    { command: "pill.stack", args: { action: "field" } },
    { command: "pill.answer", args: { question: "q1", text: "Plus court", item: "1" } },
    { command: "pill.stack", args: { action: "close", id: "q1" } },
  ]);
});

it("au oui, la lettre s’envole, puis la phrase et « Annuler » ; refusée, la raison se dit et la carte revient", async () => {
  view = { ...view, question: letter() };
  render(<PillWindow />);
  await screen.findByText("J’envoie cette réponse ?");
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
    native.emit("pill:state", {
      ...view,
      ...asked(letter()),
      phase: { kind: "failed", message: "Le serveur refuse" },
    }),
  );
  expect(await screen.findByText("Le serveur refuse")).toBeInTheDocument();
  expect(within(await findCard(/J’envoie cette réponse/)).getByText("À Claire Fournier")).toBeInTheDocument();
});

it("une action préparée : la lettre attend l’envoi réel pour s’envoler", async () => {
  view = { ...view, question: letter() };
  render(<PillWindow />);
  await screen.findByText("J’envoie cette réponse ?");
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

it("une carte d’accord se répond dans la pile, ou ouvre la conversation", async () => {
  const approval = {
    id: "a1",
    detail: "pnpm publish",
    options: [
      { id: "allow", kind: "allow" as const },
      { id: "always", kind: "allowAlways" as const },
      { id: "deny", kind: "deny" as const },
    ],
  };
  view = { ...view, ...asked(question({ question: "Publier le module", items: [], actions: [], approval })) };
  const user = userEvent.setup();
  render(<PillWindow />);
  const card = await findCard(/Publier le module/);
  expect(within(card).getByText("pnpm publish")).toBeInTheDocument();
  expect(within(card).getByRole("button", { name: "Refuser" })).toBeInTheDocument();
  // « Toujours ici » reste dans la conversation. Un accord ne se donne pas avec des mots.
  expect(within(card).queryByRole("button", { name: /Toujours ici|Répondre/ })).not.toBeInTheDocument();
  await user.click(within(card).getByRole("button", { name: "Autoriser" }));
  await user.click(within(card).getByRole("button", { name: "Ouvrir la conversation" }));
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
  // La voix demandée se nomme ; si elle n’a pas pu servir, cela se lit (AP-169).
  const voiced = (patch: object) =>
    act(() =>
      usePill.setState({
        view: { ...view, preview: { ...preview, tale: tale({ voice: "Ma voix", ...patch }) as PillTale } },
      }),
    );
  voiced({});
  expect(screen.getAllByText("Avec Ma voix")).not.toHaveLength(0);
  voiced({ voiceFailed: true });
  expect(screen.getAllByText("« Ma voix » n’a pas pu servir : une autre voix parle")).not.toHaveLength(0);
  expect(screen.queryAllByText("Avec Ma voix")).toHaveLength(0);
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

// AP-168 : la page est isolée et sans script ; une image du disque qui ne répond jamais ne la retient pas.
it("un fichier HTML se montre comme une page, même si une de ses images ne répond jamais (AP-168)", async () => {
  showContents([fileItem("1", "Diapo.html", "html")]);
  const html = `<!doctype html><title>x</title><h1>Ma diapositive</h1><img src="photos/a.png"><script>alert(1)</script>`;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "files.readImage") return new Promise(() => undefined);
    return command === "pill.file" ? { text: html } : view;
  });
  render(<OverlayWindow />);
  const frame = await screen.findByTitle<HTMLIFrameElement>("Diapo.html");
  expect(frame.getAttribute("sandbox")).toBe("allow-same-origin");
  expect(frame.srcdoc).toContain("Ma diapositive");
  expect(frame.srcdoc).not.toContain("<script");
  expect(calls.find((call) => call.command === "files.readImage")?.args).toEqual({
    path: "photos/a.png",
    base: "/Dossiers",
  });
});

it("le cœur pilote le lecteur, la fenêtre rend compte (AP-179)", async () => {
  const played = vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  const paused = vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
  const media = (playing: boolean, serial: number) => ({ playing, serial });
  showContents([fileItem("1", "Demo.mp4", "video")]);
  view = { ...view, preview: { question: "q1", item: "1", media: media(true, 3) } };
  serveFiles(() => ({ src: "alfred-view://demo", type: "video/mp4" }));
  render(<OverlayWindow />);
  await waitFor(() => expect(played).toHaveBeenCalled());
  const video = document.querySelector("video") as HTMLVideoElement;
  const reports = () => calls.filter((call) => call.command === "pill.media").map((call) => call.args);
  Object.defineProperty(video, "duration", { configurable: true, value: 600 });
  Object.defineProperty(video, "videoWidth", { configurable: true, value: 640 });
  Object.defineProperty(video, "readyState", { configurable: true, value: 4 });
  fireEvent.loadedMetadata(video);
  await waitFor(() =>
    expect(reports()).toContainEqual({ question: "q1", item: "1", serial: 3, position: 0, duration: 600 }),
  );
  act(() =>
    native.emit("pill:state", {
      ...view,
      preview: { question: "q1", item: "1", media: { ...media(false, 4), seek: { at: 120, token: 4 } } },
    }),
  );
  await waitFor(() => expect(video.currentTime).toBe(120));
  expect(paused).toHaveBeenCalled();
  fireEvent.ended(video);
  expect(reports().at(-1)).toEqual({ question: "q1", item: "1", serial: 4, ended: true });
  fireEvent.error(video);
  expect(reports()).toContainEqual({ question: "q1", item: "1", serial: 4, failed: true });
  played.mockRestore();
  paused.mockRestore();
});

it("une vidéo que le cœur ne peut pas préparer a sa fiche, et le cœur le sait (AP-179)", async () => {
  showContents([fileItem("1", "Absente.mp4", "video")]);
  serveFiles(() => Promise.reject(new Error("Ce fichier n’est plus là.")));
  render(<OverlayWindow />);
  expect(await screen.findByText("Ce fichier n’est plus là.")).toBeInTheDocument();
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: "pill.media",
      args: { question: "q1", item: "1", serial: 0, failed: true },
    }),
  );
});

it("un lien vers une vidéo du disque s’ouvre dans la grande vue, jamais un autre fichier (AP-179)", async () => {
  openLink("demo.mp4#t=120");
  openLink("file:///Dossiers/son.m4a");
  openLink("notes.txt");
  openLink("javascript:alert(1)//a.mp4");
  openLink("https://exemple.fr/demo.mp4");
  await waitFor(() =>
    expect(calls.filter((call) => call.command !== "pill.state")).toEqual([
      { command: "pill.video", args: { href: "demo.mp4#t=120" } },
      { command: "pill.video", args: { href: "file:///Dossiers/son.m4a" } },
      { command: "pill.link", args: { url: "https://exemple.fr/demo.mp4" } },
    ]),
  );
  expect(keepLocalLinks("[a](file:///Dossiers/a.mp4) [b](C:\\Videos\\b.mp4) [c](file:///C:/c.mp4)")).toBe(
    "[a](/Dossiers/a.mp4) [b](./C:\\Videos\\b.mp4) [c](./C:/c.mp4)",
  );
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

// AP-156 : la question est écrite dans la fenêtre du centre ; près de l’icône, elle ne se répète pas.
it("les contenus sont au centre : la pastille ne répète pas la question (AP-90, AP-156)", async () => {
  showContents([LETTER, REPLY], { together: true, question: "Je l’envoie ?" });
  render(<PillWindow />);
  await waitFor(() => expect(usePill.getState().view.question).toBeTruthy());
  expect(screen.queryByText("Je l’envoie ?")).not.toBeInTheDocument();
  expect(screen.queryByRole("article")).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Envoyer|Autre chose/ })).not.toBeInTheDocument();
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

// AP-166 : le cœur ouvre l’adresse, puis ferme la vue ; la page ne ferme rien elle-même.
it("un lien du web dans la grande vue passe par le cœur, un lien interne ne part pas", async () => {
  const body = "[Ouvrir dans Prime Video](https://app.primevideo.com/detail?gti=a) et [la vue](vue:films/liste)";
  view = {
    ...CLOSED_VIEW,
    question: question({ items: [{ id: "1", title: "Films", show: { label: "Films", body } }], actions: [] }),
    preview: { question: "q1", item: "1" },
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    return view;
  });
  render(<OverlayWindow />);
  await userEvent.click(await screen.findByText("Ouvrir dans Prime Video"));
  await userEvent.click(screen.getByText(/la vue/));
  expect(calls.filter(({ command }) => /link|open|preview$/.test(command))).toEqual([
    { command: "pill.link", args: { url: "https://app.primevideo.com/detail?gti=a" } },
  ]);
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
  await waitFor(() => expect(drawn()).toEqual([{ dark: false, content: "q1" }]));
  // La fenêtre se ferme : la feuille s’efface sur place, au lieu de disparaître avant le fond.
  act(() => native.emit("pill:state", CLOSED_VIEW));
  expect(letter).toBeInTheDocument();
  expect(letter.closest("[data-leaving]")).not.toBeNull();
  // Rouverte pendant le fondu : le fond remonte.
  act(() => native.emit("pill:state", shown));
  expect(letter.closest("[data-leaving]")).toBeNull();
  await waitFor(() => expect(drawn()).toHaveLength(2));
});

it("un contenu demandé mais absent de la vue : la page le dit, au lieu d’un fond flou vide (AP-133)", async () => {
  const undrawn = () => calls.filter((call) => call.command === "pill.undrawn").map((call) => call.args);
  render(<OverlayWindow />);
  await waitFor(() => expect(calls.some((call) => call.command === "pill.state")).toBe(true));
  showContents([LETTER]);
  act(() => native.emit("pill:state", { ...view, question: null }));
  await waitFor(() => expect(undrawn()).toEqual([{ cause: "empty", place: "" }]));
  expect(calls.some((call) => call.command === "pill.drawn")).toBe(false);
  // La vue suivante le porte : il se dessine, et il est lu.
  act(() => native.emit("pill:state", view));
  await waitFor(() => expect(calls.at(-1)?.args).toEqual({ dark: false, content: "q1" }));
});

it("la raison d’un échec ne cite que des lieux du code (AP-133)", () => {
  const error = new TypeError("Bonjour Paul");
  error.stack =
    "TypeError: Bonjour Paul\n at Fe (tauri://localhost/assets/pill-Dk_3.js:12:345)\nx@tauri://localhost/a.js:1:2";
  expect(placeOf(error)).toBe("TypeError pill-Dk_3.js:12:345 a.js:1:2");
  expect(placeOf("Bonjour Paul")).toBe("");
});

it("sans contenu à montrer, le calque ne montre rien", async () => {
  render(<OverlayWindow />);
  await waitFor(() => expect(calls.some((call) => call.command === "pill.state")).toBe(true));
  expect(screen.queryByRole("article")).not.toBeInTheDocument();
});

const t3 = { id: "t3", name: "T3 Code" };
const times = (text: string) => (document.body.textContent ?? "").split(text).length - 1;

it("la barre dit le sujet à la place du nom de l’agent, devant une nouvelle comme devant une réponse (AP-143)", async () => {
  render(<PillWindow />);
  const report = reportOf({ agent: t3, subject: "Icônes des agents", text: "3 images sont prêtes." });
  act(() => native.emit("pill:state", { ...view, phase: { kind: "report", ...report } }));
  // La barre écrit le sujet puis la phrase d’un seul tenant.
  expect((await screen.findAllByText("Icônes des agents 3 images sont prêtes."))[0]).toBeInTheDocument();
  expect(times("T3 Code")).toBe(0);
  const reply = { kind: "reply", text: "La build est verte", subject: "Build de nuit" };
  act(() => native.emit("pill:state", { ...view, phase: reply }));
  expect((await screen.findAllByText("Build de nuit La build est verte"))[0]).toBeInTheDocument();
});

it("la carte et la liste disent le sujet une seule fois, même quand le titre le reprend (AP-143)", async () => {
  const cards = [
    newsOf({ id: "news:1", agent: t3, subject: "Icônes des agents", text: "3 images sont prêtes." }),
    newsOf({ id: "news:2", subject: "Veille du matin", title: "Veille du matin", text: "Rien de neuf." }),
  ];
  view = { ...view, ...stacked(cards) };
  render(<PillWindow />);
  const card = await findCard(/3 images/);
  expect(card).toHaveAccessibleName(/T3 Code · Icônes des agents/);
  expect(times("Icônes des agents")).toBe(1);
  act(() => native.emit("pill:state", { ...view, ...stacked(cards, { list: true }) }));
  expect(await screen.findByText("Rien de neuf.")).toBeInTheDocument();
  expect(times("Icônes des agents")).toBe(1);
  expect(times("Veille du matin")).toBe(1);
  expect(screen.getByText("3 images sont prêtes.")).toBeInTheDocument();
});

// AP-155 : l’icône d’ouverture ne paraît que si le centre a plus à montrer ; ici, des lignes que la carte plie.
it("une question en texte seul s’ouvre au centre depuis sa carte quand elle en plie (AP-150, AP-155)", async () => {
  const user = userEvent.setup();
  // jsdom ne met rien en page : le texte de la carte est dit plus haut que sa place, donc plié.
  const tall = vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(200);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly tell: () => void) {}
      observe = () => queueMicrotask(this.tell);
      unobserve = () => undefined;
      disconnect = () => undefined;
    },
  );
  view = {
    ...view,
    ...asked(
      question({ items: [], full: "Une suite qui ne tient pas. ".repeat(30), choices: [{ id: "1", label: "Demain" }] }),
    ),
  };
  render(<PillWindow />);
  await user.click(await screen.findByRole("button", { name: /^Ouvrir au centre/ }));
  expect(calls.filter(({ command }) => command === "pill.show").at(-1)).toEqual({
    command: "pill.show",
    args: { question: "q1", item: "" },
  });
  tall.mockRestore();
  vi.unstubAllGlobals();
});

it("la grande vue d’une question sans contenu montre son texte et ses réponses (AP-150)", async () => {
  const asked = question({ items: [], actions: [], choices: [{ id: "1", label: "Demain" }] });
  view = { ...view, question: asked, preview: { question: "q1", item: "" } };
  render(<OverlayWindow />);
  // La question est le titre de la fenêtre, écrite une fois (AP-156).
  expect(await screen.findByRole("heading", { name: "Quel ticket traiter d’abord ?" })).toBeInTheDocument();
  expect(screen.getAllByText("Quel ticket traiter d’abord ?")).toHaveLength(1);
  expect(screen.getByRole("button", { name: "Demain" })).toBeInTheDocument();
});

it("une question écrite dans une réponse montre la réponse entière et un champ (AP-150)", async () => {
  const written = question({
    question: "Je les archive ?",
    full: "Quarante mails rangés. Je les archive ?",
    items: [],
    actions: [],
  });
  view = { ...view, ...asked(written) };
  render(<PillWindow />);
  const card = await findCard(/Je les archive/);
  expect(await within(card).findByText("Quarante mails rangés. Je les archive ?")).toBeInTheDocument();
  expect(within(card).getByRole("button", { name: "Répondre…" })).toBeInTheDocument();
});

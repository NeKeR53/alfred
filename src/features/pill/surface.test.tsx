/**
 * Ce qu’Alfred dit de lui-même dans la pastille (AP-54, AP-56, AP-63, AP-103) : une ligne, puis sa carte dans la pile, à sa
 * forme et avec ses gestes (AP-130) ; et une demande confiée (AP-91).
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

import { newsOf, PLACE, reportOf, stacked } from "../../../tests/support/pillPlace";
import { invoke } from "../../lib/native";
import { NO_ACTIVITIES, useActivities } from "./activities";
import { CLOSED_VIEW, type PillFile, type PillNotice, type PillPhase, type PillReport, type PillView } from "./api";
import { keepLines } from "./LongText";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";
import { headline } from "./words";

let calls: { command: string; args: unknown }[];
let hang: boolean;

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
  useActivities.setState({ view: NO_ACTIVITIES, roster: [] });
  calls = [];
  hang = false;
  vi.mocked(invoke).mockImplementation((command, args) => {
    calls.push({ command, args });
    if (hang) return new Promise(() => undefined);
    if (command === "files.readImage") return Promise.resolve({ dataUrl: PIXEL });
    return Promise.resolve(command === "pill.state" ? CLOSED_VIEW : null);
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

const sent = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);
const show = (phase: PillPhase, extra: Partial<PillView> = {}) =>
  act(() => native.emit("pill:state", { ...CLOSED_VIEW, ...extra, phase }));

const says = (patch: Partial<PillReport>) => show({ kind: "report", ...reportOf(patch) });
/** Sa carte, dans la pile ouverte. */
const card = async (patch: Parameters<typeof newsOf>[0], name: string | RegExp, copied?: string) => {
  const { cards, stack } = stacked([newsOf(patch)]);
  await show({ kind: "closed" }, { cards, ...(stack ? { stack: { ...stack, ...(copied ? { copied } : {}) } } : {}) });
  return screen.findByRole("article", { name });
};
const buttons = (inside: HTMLElement) =>
  within(inside)
    .getAllByRole("button")
    .map((button) => button.getAttribute("aria-label") ?? button.textContent);

const PIXEL = "data:image/png;base64,iVBORw0KGgo=";
const LONG =
  "Le ticket PROJ-12 est fermé, la caisse remarche et l’équipe du magasin a été prévenue par message. Le correctif part ce soir avec la version 4.2, et je regarderai demain matin que les ventes de la nuit sont bien remontées.";
const START = "Le ticket PROJ-12 est fermé, la caisse remarche et l’équipe du magasin a été prévenue par…";

it("un compte rendu tient en une ligne, sans bouton ; un clic ouvre sa carte, avec le texte entier", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await says({ text: LONG });
  const line = await screen.findByText(START);
  expect(screen.queryByRole("button", { name: /Ouvrir|Fermer/ })).not.toBeInTheDocument();
  await user.click(line);
  expect(sent("pill.read")).toHaveLength(1);

  const news = await card({ text: LONG }, `Alfred. ${START}`);
  expect(within(news).getByText(LONG)).toBeInTheDocument();
  // Un clic sur le texte le déplie : rien ne s’ouvre.
  await user.click(within(news).getByText(LONG));
  expect(sent("pill.open")).toHaveLength(0);
  expect(buttons(news)).toEqual(["Ouvrir la conversation", "Fermer"]);
  await user.click(within(news).getByRole("button", { name: "Ouvrir la conversation" }));
  await user.click(within(news).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.open")).toEqual([{ conversation: "c9" }]);
  expect(sent("pill.stack")).toEqual([{ action: "close", id: "news:1" }]);
});

it("« Lire ici » montre ce qui est annoncé, d’une nouvelle comme d’une question à lire (AP-113)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const mail = { title: "Mail de Paul", text: "Il attend une réponse.", content: "content:1", conversation: "c9" };
  const news = await card(mail, "Alfred. Mail de Paul");
  await user.click(within(news).getByRole("button", { name: "Lire ici" }));
  expect(sent("pill.open")).toEqual([{ content: "content:1", conversation: "c9" }]);

  const question = {
    id: "q1",
    conversation: "agent:mails",
    agent: "Mails",
    question: "Mail de Claire",
    items: [{ id: "1", title: "Mail de Claire", show: { label: "Mail de Claire", body: LONG } }],
    choices: [],
    actions: [],
    askedAt: 1,
  };
  await show({ kind: "closed" }, { question, ...stacked([{ card: "question", question }]) });
  await user.click(await screen.findByRole("button", { name: "Lire ici" }));
  expect(sent("pill.show")).toEqual([{ question: "q1" }]);
  expect(sent("pill.open")).toHaveLength(1);
});

it("trois mails sont trois lignes, sous une seule carte", async () => {
  render(<PillWindow />);
  const lines = ["Paul", "Léa", "Claire"].map((who, index) => ({
    id: String(index),
    title: `Mail de ${who}`,
    detail: `Objet ${index}`,
  }));
  const news = await card({ title: "3 mails", content: "content:1", lines }, "Alfred. 3 mails");
  expect(within(news).getAllByRole("listitem")).toHaveLength(3);
  expect(within(news).getByText("Objet 2")).toBeInTheDocument();
  expect(buttons(news)).toEqual(["Lire ici", "Fermer"]);
});

const file = (name: string, kind?: PillFile["kind"]): PillFile => ({
  path: `/docs/${name}`,
  size: 240_000,
  ...(kind ? { kind } : {}),
});
const lineOf = (one: PillFile, index = 0) => ({ id: String(index), title: one.path, file: one });

it("un document que la grande vue connaît se voit ici ; un autre s’ouvre dans son application (AP-130)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const pdf = file("Contrat.pdf", "pdf");
  let news = await card({ title: "Le contrat", content: "content:1", lines: [lineOf(pdf)] }, "Alfred. Le contrat");
  expect(within(news).getByText("Contrat.pdf")).toBeInTheDocument();
  expect(within(news).getByText(/^PDF · 240/)).toBeInTheDocument();
  await user.click(within(news).getByRole("button", { name: "Voir ici" }));
  expect(sent("pill.open")).toEqual([{ content: "content:1", conversation: "c9" }]);
  await user.click(within(news).getByRole("button", { name: "Copier le fichier" }));
  expect(sent("pill.copy")).toEqual([{ paths: [pdf.path], what: `news:1\n${pdf.path}` }]);
  // Copier laisse la carte, et se lit sur l’icône : le cœur le dit, puis l’efface.
  news = await card(
    { title: "Le contrat", content: "content:1", lines: [lineOf(pdf)] },
    "Alfred. Le contrat",
    `news:1\n${pdf.path}`,
  );
  expect(await within(news).findByRole("button", { name: "Copié" })).toBeInTheDocument();
  expect(sent("pill.stack")).toEqual([]);

  const sheet = file("Budget.xlsx");
  news = await card(
    { id: "news:2", title: "Le budget", content: "content:2", lines: [lineOf(sheet)] },
    "Alfred. Le budget",
  );
  expect(within(news).queryByRole("button", { name: "Voir ici" })).not.toBeInTheDocument();
  await user.click(within(news).getByRole("button", { name: "Ouvrir dans l’application" }));
  expect(sent("files.open")).toEqual([{ path: sheet.path }]);
  // Ouvert, il est vu : sa carte se range.
  await waitFor(() => expect(sent("pill.stack")).toEqual([{ action: "close", id: "news:2" }]));
});

it("cinq documents ont chacun leurs gestes ; « Copier les 5 » les prend tous", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const files = [
    file("a.pdf", "pdf"),
    file("b.docx", "word"),
    file("c.xlsx", "sheet"),
    file("d.mp4", "video"),
    file("e.zip"),
  ];
  const news = await card(
    { title: "5 documents", content: "content:1", lines: files.map(lineOf) },
    "Alfred. 5 documents",
  );
  await user.click(within(news).getByRole("button", { name: "Copier les 5" }));
  const [, second] = within(news).getAllByRole("listitem");
  await user.click(within(second as HTMLElement).getByRole("button", { name: /Montrer dans/ }));
  // « Voir ici » d’une ligne met ce document devant, dans la grande vue.
  await user.click(within(second as HTMLElement).getByRole("button", { name: "Voir ici" }));
  expect(sent("pill.open")).toEqual([{ content: "content:1", conversation: "c9", item: "1" }]);
  expect(sent("pill.copy")).toEqual([{ paths: files.map(({ path }) => path), what: "news:1" }]);
  expect(sent("files.reveal")).toEqual([{ path: "/docs/b.docx" }]);
});

it("des images se voient dans la carte ; illisibles ou lentes, elles ne la retiennent pas", async () => {
  vi.spyOn(console, "warn").mockImplementation(() => undefined);
  const { unmount } = render(<PillWindow />);
  const lines = [1, 2].map((index) => ({ id: String(index), title: `Photo ${index}`, image: `/photos/${index}.jpg` }));
  const photos = { title: "2 photos", content: "content:1", lines };
  await card(photos, "Alfred. 2 photos");
  expect(await screen.findByRole("img", { name: "Photo 2" })).toHaveAttribute("src", PIXEL);
  unmount();

  for (const answer of [() => new Promise<never>(() => undefined), () => Promise.reject(new Error("illisible"))]) {
    vi.mocked(invoke).mockImplementation((command) =>
      command === "files.readImage" ? answer() : Promise.resolve(command === "pill.state" ? CLOSED_VIEW : null),
    );
    const again = render(<PillWindow />);
    const news = await card(photos, "Alfred. 2 photos");
    expect(within(news).getByRole("button", { name: "Voir ici" })).toBeEnabled();
    expect(screen.queryByRole("img", { name: "Photo 1" })).not.toBeInTheDocument();
    again.unmount();
  }
});

it("le résultat d’un agent le nomme une fois ; un échec le dit, avec sa cause et « Réessayer » (AP-56, AP-63)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const agent = { id: "mails", name: "Mails" };
  const told = { conversation: "agent:mails", title: "Paul attend une réponse", text: "Le devis du portail.", agent };
  await says(told);
  expect(await screen.findByText("Mails Paul attend une réponse")).toBeInTheDocument();
  expect(within(await card(told, "Mails. Paul attend une réponse")).getByText("Le devis du portail.")).toBeVisible();
  await says({ ...told, title: "Mails a trié la boîte" });
  expect(await screen.findByText("Mails a trié la boîte")).toBeInTheDocument();
  await card({ ...told, title: "Mails a trié la boîte" }, "Mails. a trié la boîte");

  const cause = "Connexion à la messagerie refusée.";
  const broken = { id: "news:2", conversation: "agent:mails", text: cause, agent, failed: true };
  await says(broken);
  expect(await screen.findByText("Mails n’a pas pu finir")).toBeInTheDocument();
  const news = await card(broken, "Mails. Je n’ai pas pu finir");
  expect(within(news).getByText(cause)).toBeInTheDocument();
  await user.click(within(news).getByRole("button", { name: "Copier l’erreur" }));
  expect(sent("pill.copy")).toEqual([{ text: cause, what: "news:2" }]);
  await user.click(within(news).getByRole("button", { name: "Réessayer" }));
  expect(sent("pill.stack")).toEqual([
    { action: "tell", id: "agent:mails", text: "Réessaie." },
    { action: "close", id: "news:2" },
  ]);
});

it("une panne d’Alfred se dit en une ligne ; un clic ouvre sa carte", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await show({ kind: "failed", message: "Le modèle ne répond pas.", conversation: "c1" });
  await user.click(await screen.findByText("Le modèle ne répond pas."));
  expect(sent("pill.read")).toHaveLength(1);
});

it("une réponse longue se lit entière dans sa carte, avec sa mise en forme (AP-54, AP-113)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const text = "# Devis\n\nBonne journée,\r\nPaul Martin\n12 rue des Lilas\n\n- un\n- deux\n\n```\na\nb\n```";
  const news = await card({ title: "Le mail de Paul", text, whole: true }, "Alfred. Le mail de Paul");
  const signature = await within(news).findByText(/Bonne journée,/);
  expect(signature.querySelectorAll("br")).toHaveLength(2);
  expect(within(news).getByRole("heading", { name: "Devis" })).toBeInTheDocument();
  expect(
    within(news)
      .getAllByRole("listitem")
      .map((item) => item.textContent?.trim()),
  ).toEqual(["un", "deux"]);
  expect(keepLines("```\na\nb\n```\nfin")).toBe("```\na\nb\n```\nfin  ");
  await user.click(within(news).getByRole("button", { name: "Copier la réponse" }));
  // La suite se demande à Alfred, dans la carte.
  await user.click(within(news).getByRole("button", { name: "Répondre…" }));
  await user.type(within(news).getByRole("textbox"), "Et hier ?{Enter}");
  expect(sent("pill.copy")).toEqual([{ text: `Le mail de Paul\n${text}`, what: "news:1" }]);
  await waitFor(() =>
    expect(sent("pill.stack")).toEqual([
      { action: "field" },
      { action: "tell", id: "agent:alfred", text: "Et hier ?" },
      { action: "close", id: "news:1" },
    ]),
  );
});

it("vingt cartes en liste : une ligne chacune, un clic déplie la sienne (AP-130)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const cards: PillNotice[] = Array.from({ length: 20 }, (_, index) =>
    newsOf({ id: `news:${index}`, title: `Nouvelle ${index}`, text: `Le détail ${index}` }),
  );
  await show({ kind: "closed" }, stacked(cards, { list: true }));
  expect(await screen.findAllByRole("article")).toHaveLength(20);
  expect(screen.queryByText("Le détail 7")).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /Nouvelle 7/ }));
  expect(screen.getByText("Le détail 7")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "20 à voir, Revenir à la pile" }));
  expect(sent("pill.stack")).toEqual([{ action: "list", open: false }]);
});

it("au clavier : ← →, un chiffre, Suppr, Maj + Suppr et Échap (AP-130)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const cards = [newsOf({ id: "news:1", title: "Un", content: "content:1" }), newsOf({ id: "news:2", title: "Deux" })];
  await show({ kind: "closed" }, stacked(cards, { keys: true }));
  await waitFor(() => expect(screen.getByRole("region", { name: "Notifications" })).toHaveFocus());
  await user.keyboard("{ArrowRight}1{Delete}{Shift>}{Delete}{/Shift}{Escape}");
  expect(sent("pill.stack")).toEqual([
    { action: "front", id: "news:2" },
    { action: "close", id: "news:1" },
    { action: "closeAll" },
  ]);
  expect(sent("pill.open")).toEqual([{ content: "content:1", conversation: "c9" }]);
  expect(sent("pill.dismiss")).toHaveLength(1);
});

it("un cœur qui ne répond jamais ne fige ni la carte ni ses gestes", async () => {
  hang = true;
  const user = userEvent.setup();
  render(<PillWindow />);
  const news = await card({ text: LONG }, `Alfred. ${START}`);
  await user.click(within(news).getByRole("button", { name: "Ouvrir la conversation" }));
  await user.click(within(news).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.open")).toHaveLength(1);
  expect(sent("pill.stack")).toHaveLength(1);
  expect(within(news).getByRole("button", { name: "Ouvrir la conversation" })).toBeEnabled();
});

it("une demande confiée se dit une fois ; l’agent est nommé quand il est sûr, et une correction suit (AP-91)", async () => {
  render(<PillWindow />);
  const text = "Quand est mon prochain rendez-vous ?";
  await show({ kind: "closed" }, { sent: { text, agent: "Mails" } });
  expect(await screen.findByText("Mails s’en occupe")).toBeInTheDocument();
  await show({ kind: "closed" }, { sent: { text, agent: "Agenda" } });
  expect(await screen.findByText("Agenda s’en occupe")).toBeInTheDocument();
  // Dit : la pastille se replie, Alfred se repose (AP-115). Au survol, il le redit.
  await show({ kind: "closed" }, { sent: { text, agent: "Agenda", told: true } });
  await waitFor(() => expect(screen.queryByText("Agenda s’en occupe")).not.toBeInTheDocument());
  await show({ kind: "closed" }, { sent: { text, agent: "Agenda", told: true }, hover: true });
  expect(await screen.findByText("Agenda s’en occupe")).toBeInTheDocument();
});

it("la première ligne se lit sans mise en forme, coupée entre deux mots", () => {
  expect(headline("\n## **Résumé** du [mail](https://exemple.fr)\nSuite")).toBe("Résumé du mail");
  expect(headline(LONG)).toBe(START);
  expect(headline("é".repeat(90))).toBe("é".repeat(90));
  expect(headline("")).toBe("");
});

it("l’écoute d’une réunion se lit sans survol, même pendant qu’Alfred réfléchit, puis laisse la place", async () => {
  render(<PillWindow />);
  show({ kind: "thinking" }, { hearing: "J’ouvre le micro" });
  expect(screen.getByText("J’ouvre le micro")).toBeVisible();
  show({ kind: "closed" }, { hearing: "J’écoute la réunion" });
  expect(screen.getByText("J’écoute la réunion")).toBeVisible();
  await waitFor(() => expect(screen.queryByText("J’ouvre le micro")).toBeNull());
  show({ kind: "closed" }, { hearing: "L’écoute n’a pas démarré" });
  expect(screen.getByText("L’écoute n’a pas démarré")).toBeVisible();
  show({ kind: "closed" });
  await waitFor(() => expect(screen.queryByText("L’écoute n’a pas démarré")).toBeNull());
});

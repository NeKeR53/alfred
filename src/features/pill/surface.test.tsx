/**
 * Ce qu’Alfred dit de lui-même dans la pastille (AP-54, AP-56, AP-63, AP-103) : une ligne d’abord, le texte entier dans la
 * bulle à la demande, une question devant, et une demande confiée (AP-91).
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

import { PLACE } from "../../../tests/support/pillPlace";
import { invoke } from "../../lib/native";
import { NO_ACTIVITIES, useActivities } from "./activities";
import { CLOSED_VIEW, type PillPhase, type PillView } from "./api";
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
    return Promise.resolve(command === "pill.state" ? CLOSED_VIEW : null);
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

const sent = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);
const show = (phase: PillPhase, extra: Partial<PillView> = {}) =>
  act(() => native.emit("pill:state", { ...CLOSED_VIEW, ...extra, phase }));

const LONG =
  "Le ticket PROJ-12 est fermé, la caisse remarche et l’équipe du magasin a été prévenue par message. Le correctif part ce soir avec la version 4.2, et je regarderai demain matin que les ventes de la nuit sont bien remontées.";
const START = "Le ticket PROJ-12 est fermé, la caisse remarche et l’équipe du magasin a été prévenue par…";

it("un compte rendu tient en une ligne ; un clic l’ouvre en entier, avec « Ouvrir » et « Fermer »", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const phase: PillPhase = { kind: "report", conversation: "c9", text: LONG };
  await show(phase);
  await user.click(await screen.findByText(START));
  expect(sent("pill.read")).toHaveLength(1);

  await show(phase, { opened: true });
  const card = await screen.findByRole("alertdialog", { name: "Le travail est fini" });
  expect(await within(card).findByText(LONG)).toBeInTheDocument();
  await user.click(within(card).getByRole("button", { name: "Ouvrir" }));
  await user.click(within(card).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.open")).toEqual([{ conversation: "c9" }]);
  expect(sent("pill.close")).toEqual([{ surface: "message" }]);
  expect(sent("pill.dismiss")).toHaveLength(0);
});

it("« Ouvrir » montre ce qui est annoncé, d’une nouvelle comme d’une carte à lire seulement (AP-113)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const told: PillPhase = {
    kind: "report",
    conversation: "agent:mails",
    title: "Mail de Paul",
    text: LONG,
    content: "content:1",
  };
  await show(told, { opened: true });
  await user.click(await screen.findByRole("button", { name: "Ouvrir" }));
  expect(sent("pill.open")).toEqual([{ content: "content:1", conversation: "agent:mails" }]);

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
  await show({ kind: "closed" }, { question });
  await user.click(await screen.findByRole("button", { name: "Ouvrir" }));
  expect(sent("pill.show")).toEqual([{ question: "q1", item: "1" }]);
  expect(sent("pill.open")).toHaveLength(1);
});

it("une nouvelle qui a un contenu porte « Ouvrir » et « Fermer » sans clic ; une nouvelle simple, non (AP-116)", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  const told: PillPhase = { kind: "report", conversation: "agent:mails", title: "3 mails", text: "" };
  await show(told);
  expect(await screen.findByText("3 mails")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Ouvrir" })).toBeNull();

  await show({ ...told, content: "content:1" });
  await user.click(await screen.findByRole("button", { name: "Ouvrir" }));
  expect(sent("pill.open")).toEqual([{ content: "content:1", conversation: "agent:mails" }]);
  await user.click(screen.getByRole("button", { name: "Fermer" }));
  expect(sent("pill.close")).toEqual([{ surface: "message" }]);
  expect(sent("pill.read")).toHaveLength(0);
});

it("le résultat d’un agent le nomme ; un échec le dit, avec sa cause dans la bulle (AP-56, AP-63)", async () => {
  render(<PillWindow />);
  const mails = { id: "mails", name: "Mails" };
  const told: PillPhase = {
    kind: "report",
    conversation: "agent:mails",
    title: "Paul attend une réponse",
    text: "Le devis du portail.",
    agent: mails,
  };
  await show(told);
  expect(await screen.findByText("Mails Paul attend une réponse")).toBeInTheDocument();
  await show(told, { opened: true });
  expect(await screen.findByRole("alertdialog", { name: "Mails Paul attend une réponse" })).toBeInTheDocument();
  expect(await screen.findByText("Le devis du portail.")).toBeInTheDocument();

  const broken: PillPhase = {
    kind: "report",
    conversation: "agent:mails",
    text: "Connexion à la messagerie refusée.",
    agent: mails,
    failed: true,
  };
  await show(broken);
  expect(await screen.findByText("Mails n’a pas pu finir")).toBeInTheDocument();
  await show(broken, { opened: true });
  expect(await screen.findByRole("alertdialog", { name: "Mails Je n’ai pas pu finir" })).toBeInTheDocument();
  expect(await screen.findByText("Connexion à la messagerie refusée.")).toBeInTheDocument();
});

it("une nouvelle qui nomme déjà l’agent ne répète pas son nom", async () => {
  render(<PillWindow />);
  const told: PillPhase = {
    kind: "report",
    conversation: "agent:mails",
    title: "Mails a trié la boîte",
    text: "Douze messages classés.",
    agent: { id: "mails", name: "Mails" },
  };
  await show(told);
  expect(await screen.findByText("Mails a trié la boîte")).toBeInTheDocument();
  await show(told, { opened: true });
  expect(await screen.findByRole("alertdialog", { name: "Mails a trié la boîte" })).toBeInTheDocument();
});

it("une panne se dit en une ligne ; ouverte, elle donne la conversation", async () => {
  const user = userEvent.setup();
  render(<PillWindow />);
  await show({ kind: "failed", message: "Le modèle ne répond pas.", conversation: "c1" });
  expect(await screen.findByText("Le modèle ne répond pas.")).toBeInTheDocument();
  await show({ kind: "failed", message: "Le modèle ne répond pas.", conversation: "c1" }, { opened: true });
  const card = await screen.findByRole("alertdialog", { name: "Je n’ai pas pu finir" });
  await user.click(within(card).getByRole("button", { name: "Ouvrir" }));
  expect(sent("pill.open")).toEqual([{ conversation: "c1" }]);
});

it("un mail garde ses retours à la ligne ; un titre, une liste et du code restent mis en forme (AP-113)", async () => {
  render(<PillWindow />);
  const text = "# Devis\n\nBonne journée,\r\nPaul Martin\n12 rue des Lilas\n\n- un\n- deux\n\n```\na\nb\n```";
  await show({ kind: "longReply", conversation: "c1", text }, { asked: "Le mail de Paul" });
  const card = await screen.findByRole("alertdialog", { name: "Le mail de Paul" });
  const signature = await within(card).findByText(/Bonne journée,/);
  expect(signature.querySelectorAll("br")).toHaveLength(2);
  expect(within(card).getByRole("heading", { name: "Devis" })).toBeInTheDocument();
  expect(
    within(card)
      .getAllByRole("listitem")
      .map((item) => item.textContent?.trim()),
  ).toEqual(["un", "deux"]);
  expect(keepLines("```\na\nb\n```\nfin")).toBe("```\na\nb\n```\nfin  ");
});

it("une réponse longue se lit entière dans la bulle, sous la demande rappelée (AP-54)", async () => {
  render(<PillWindow />);
  await show(
    { kind: "longReply", conversation: "c1", text: `Tes mails :\n\n- ${LONG}\n- Dernier mail` },
    { asked: "Où en est PROJ-12 ?" },
  );
  const card = await screen.findByRole("alertdialog", { name: "Où en est PROJ-12 ?" });
  expect(await within(card).findByText("Dernier mail")).toBeInTheDocument();
  expect(within(card).getByText(LONG)).toBeInTheDocument();
});

it("une question passe devant un compte rendu ; répondue, il revient", async () => {
  render(<PillWindow />);
  const question = {
    id: "q1",
    conversation: "c1",
    agent: "Builder",
    question: "Je publie ?",
    items: [],
    choices: [{ id: "oui", label: "Oui" }],
    actions: [],
    askedAt: 1,
  };
  await show({ kind: "report", conversation: "c9", text: "La page est prête" }, { question });
  // Un autre agent qu’Alfred se nomme.
  expect(await screen.findByRole("alertdialog", { name: "Builder Je publie ?" })).toBeInTheDocument();
  expect(screen.queryByText("La page est prête")).not.toBeInTheDocument();
  await show({ kind: "report", conversation: "c9", text: "La page est prête" });
  expect(await screen.findByText("La page est prête")).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
});

it("fermer la bulle d’une question ne ferme qu’elle", async () => {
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
  const card = await screen.findByRole("alertdialog", { name: "Quelle station ?" });
  await user.click(within(card).getByRole("button", { name: "Fermer" }));
  expect(sent("pill.close")).toEqual([{ surface: "question" }]);
  expect(sent("pill.dismiss")).toHaveLength(0);
});

it("un cœur qui ne répond jamais ne fige ni la bulle ni ses boutons", async () => {
  hang = true;
  const user = userEvent.setup();
  render(<PillWindow />);
  await show({ kind: "report", conversation: "c9", text: LONG }, { opened: true });
  await user.click(await screen.findByRole("button", { name: "Ouvrir" }));
  await user.click(screen.getByRole("button", { name: "Fermer" }));
  expect(sent("pill.open")).toHaveLength(1);
  expect(sent("pill.close")).toEqual([{ surface: "message" }]);
  expect(screen.getByRole("button", { name: "Ouvrir" })).toBeEnabled();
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

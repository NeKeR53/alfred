import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { invoke } from "../lib/native";
import type { ResolvedPage, Snapshot } from "../lib/types";
import { PageWindow, pageWindowReference } from "./PageWindow";
import { useShell } from "./store";

vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

vi.mock("../lib/native", () => ({
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
  frameBase: (base: string) => base,
  inTauri: false,
}));

function page(reference: string, title: string, extra: Partial<ResolvedPage> = {}): ResolvedPage {
  const [module, id] = reference.split("@")[0].split("/");
  return {
    reference,
    module,
    id,
    title,
    icon: null,
    description: "",
    hidden: false,
    readOnly: false,
    missing: true,
    errors: [],
    uses: {},
    panel: null,
    ...extra,
  };
}

const snapshot = (): Snapshot => ({
  path: "/espace",
  name: "Espace",
  accent: null,
  sections: [
    {
      id: "jira/principal@acme",
      module: "jira",
      label: "Jira — Acme",
      icon: null,
      color: null,
      hidden: false,
      pages: [page("jira/tickets@acme", "Tickets", { instance: "acme" })],
      instance: "acme",
      instanceOf: "jira/principal",
    },
    {
      id: "mail/principal",
      module: "mail",
      label: "Mail",
      icon: null,
      color: null,
      hidden: false,
      pages: [page("mail/boite", "Boîte")],
      waiting: "Le client « Mail » n’a encore aucune instance.",
    },
  ],
  settingsPages: [],
  modules: [],
  functions: [],
  bindings: {},
  problems: [],
  layout: { sections: [] },
});

beforeEach(() => {
  useShell.setState({ snapshot: snapshot(), activeTab: {} });
  delete (window as { __ALFRED_PAGE_WINDOW__?: unknown }).__ALFRED_PAGE_WINDOW__;
});

it("reconnaît une fenêtre de page à la référence posée par Rust", () => {
  expect(pageWindowReference()).toBeNull();
  (window as { __ALFRED_PAGE_WINDOW__?: unknown }).__ALFRED_PAGE_WINDOW__ = { reference: "jira/tickets@acme" };
  expect(pageWindowReference()).toBe("jira/tickets@acme");
});

it("affiche la page seule, sans le menu de l’espace de travail", () => {
  render(<PageWindow reference="jira/tickets@acme" />);
  expect(screen.getByRole("heading", { name: "Tickets" })).toBeInTheDocument();
  expect(screen.getByText("Page en cours de création")).toBeInTheDocument();
  expect(screen.queryByRole("row", { name: "Mail" })).not.toBeInTheDocument();
});

it("garde l’attente d’une section par instance, et dit quand la page a disparu", () => {
  const { unmount } = render(<PageWindow reference="mail/boite" />);
  expect(screen.getByText("Le client « Mail » n’a encore aucune instance.")).toBeInTheDocument();
  unmount();
  render(<PageWindow reference="jira/tickets@autre" />);
  expect(screen.getAllByText("Page introuvable").length).toBeGreaterThan(0);
});

it("affiche la conversation d’une page agent", async () => {
  // Un cœur qui ne répond jamais ne retient pas la page.
  vi.mocked(invoke).mockReturnValue(new Promise(() => undefined));
  const agent = page("mail/questions", "Questions", { missing: false, agent: { instruction: "", functions: [] } });
  const space = snapshot();
  space.sections[1].pages = [agent];
  space.sections[1].waiting = undefined;
  useShell.setState({ snapshot: space });
  render(
    <PageWindow
      reference="mail/questions"
      renderAgentPage={{ main: () => <p>Conversation de la page</p>, detail: () => null }}
    />,
  );
  expect(await screen.findByText("Conversation de la page", {}, { timeout: 3_000 })).toBeInTheDocument();
});

/** Cœur simulé pour `start()` : `space.snapshot` répond par `snapshotAnswer`. */
function coreAnswering(snapshotAnswer: () => Promise<unknown>) {
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === "app.info") return { version: "test" };
    if (command === "space.snapshot") return snapshotAnswer();
    if (command === "settings.getMany") return {};
    return null;
  });
}

it("dit qu’un espace illisible est une panne, pas une absence, et le relit sur « Réessayer »", async () => {
  (window as { __ALFRED_PAGE_WINDOW__?: unknown }).__ALFRED_PAGE_WINDOW__ = { reference: "jira/tickets@acme" };
  useShell.setState({ snapshot: undefined, info: null, startupError: null });
  coreAnswering(() => Promise.reject(new Error("Le cœur ne répond pas.")));
  await useShell.getState().start();
  expect(useShell.getState().startupError).toBe("Le cœur ne répond pas.");
  expect(useShell.getState().snapshot).toBeNull();
  render(<PageWindow reference="jira/tickets@acme" />);
  expect(screen.getByText("L’espace de travail n’a pas pu être lu")).toBeInTheDocument();
  expect(screen.getByText("Le cœur ne répond pas.")).toBeInTheDocument();
  expect(screen.queryByText(/Aucun espace de travail n’est ouvert/)).not.toBeInTheDocument();

  coreAnswering(async () => snapshot());
  fireEvent.click(screen.getByRole("button", { name: "Réessayer" }));
  expect(await screen.findByRole("heading", { name: "Tickets" })).toBeInTheDocument();
  expect(useShell.getState().startupError).toBeNull();
});

it("en panne, la barre du haut ne dit pas « introuvable » ni ne répète le titre de l’encart", async () => {
  (window as { __ALFRED_PAGE_WINDOW__?: unknown }).__ALFRED_PAGE_WINDOW__ = { reference: "jira/tickets@acme" };
  useShell.setState({ snapshot: undefined, info: null, startupError: null });
  coreAnswering(() => Promise.reject(new Error("Le cœur ne répond pas.")));
  await useShell.getState().start();
  render(<PageWindow reference="jira/tickets@acme" />);
  expect(screen.getByRole("heading", { name: "Page" })).toBeInTheDocument();
  expect(screen.queryByText("Page introuvable")).not.toBeInTheDocument();
  expect(screen.getAllByText("L’espace de travail n’a pas pu être lu")).toHaveLength(1);
});

it("en panne avec l’espace déjà reçu, la page garde son nom", async () => {
  (window as { __ALFRED_PAGE_WINDOW__?: unknown }).__ALFRED_PAGE_WINDOW__ = { reference: "jira/tickets@acme" };
  useShell.setState({ startupError: null });
  coreAnswering(() => Promise.reject(new Error("Le cœur ne répond pas.")));
  await useShell.getState().start();
  render(<PageWindow reference="jira/tickets@acme" />);
  expect(screen.getByRole("heading", { name: "Tickets" })).toBeInTheDocument();
  expect(screen.queryByText("Page introuvable")).not.toBeInTheDocument();
});

it("garde l’espace déjà reçu quand sa relecture échoue", async () => {
  (window as { __ALFRED_PAGE_WINDOW__?: unknown }).__ALFRED_PAGE_WINDOW__ = { reference: "jira/tickets@acme" };
  useShell.setState({ startupError: null });
  coreAnswering(() => Promise.reject(new Error("Le cœur ne répond pas.")));
  await useShell.getState().start();
  expect(useShell.getState().snapshot?.path).toBe("/espace");
  expect(useShell.getState().startupError).toBe("Le cœur ne répond pas.");
});

it("ne prend pour une absence que le refus « aucun espace ouvert » du cœur", async () => {
  (window as { __ALFRED_PAGE_WINDOW__?: unknown }).__ALFRED_PAGE_WINDOW__ = { reference: "jira/tickets@acme" };
  useShell.setState({ snapshot: undefined, startupError: null });
  coreAnswering(() => Promise.reject(new Error("Aucun espace de travail n’est ouvert.")));
  await useShell.getState().start();
  expect(useShell.getState().snapshot).toBeNull();
  expect(useShell.getState().startupError).toBeNull();
  render(<PageWindow reference="jira/tickets@acme" />);
  expect(screen.getByText(/Aucun espace de travail n’est ouvert/)).toBeInTheDocument();
});

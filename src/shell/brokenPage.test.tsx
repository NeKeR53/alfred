/** Une erreur de rendu ne vide plus la fenêtre : elle se dit à la place de la page, le menu reste. */
import { render, screen, within } from "@testing-library/react";
import { NotificationCenter } from "socle-ui";
import { beforeEach, expect, it, vi } from "vitest";
import { invoke } from "../lib/native";
import type { ResolvedPage, Snapshot } from "../lib/types";
import { AppShell } from "./AppShell";
import { handleFrameRequest } from "./frameBridge";
import { useNotifications } from "./notifications";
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
  invoke: vi.fn(async () => null),
  onNativeEvent: vi.fn(() => () => undefined),
  frameBase: (base: string) => base,
  inTauri: true,
  openPageWindow: vi.fn(async () => undefined),
  notifySystem: vi.fn(async () => false),
}));

const page: ResolvedPage = {
  reference: "suivi/taches",
  module: "suivi",
  id: "taches",
  title: "Tâches",
  icon: null,
  description: "",
  hidden: false,
  readOnly: false,
  missing: false,
  errors: [],
  uses: {},
  panel: null,
  agent: { agent: "alfred" } as unknown as NonNullable<ResolvedPage["agent"]>,
};

const snapshot: Snapshot = {
  path: "/espace",
  name: "Espace",
  accent: null,
  sections: [
    {
      id: "suivi/principal",
      module: "suivi",
      label: "Suivi",
      icon: "list-checks",
      color: null,
      hidden: false,
      pages: [page],
    },
  ],
  settingsPages: [],
  modules: [],
  functions: [],
  bindings: {},
  problems: [],
  layout: { sections: [] },
};

function Boom(): never {
  throw new Error("page cassée");
}

const broken = "Cette vue ne peut pas être affichée.";
const menu = () => within(screen.getByRole("treegrid", { name: "Navigation principale" }));

beforeEach(() => {
  vi.spyOn(console, "error").mockImplementation(() => undefined);
  vi.mocked(invoke).mockImplementation(async () => null as never);
  useNotifications.setState({ items: [], toasts: [] });
});

it("la page Agent plante : l’alerte prend sa place, le menu reste", async () => {
  useShell.setState({ snapshot, view: { kind: "agent" }, activeTab: {} });
  render(<AppShell agent={<Boom />} agentAvailable settingsTabs={[]} />);
  expect(await screen.findByText(broken)).toBeInTheDocument();
  expect(menu().getByRole("row", { name: "Suivi" })).toBeInTheDocument();
});

it("une page de module plante dans la coquille : le menu reste", async () => {
  useShell.setState({ snapshot, view: { kind: "section", id: "suivi/principal" }, activeTab: {} });
  render(
    <AppShell
      agent={null}
      agentAvailable
      settingsTabs={[]}
      renderAgentPage={{ main: () => <Boom />, detail: () => null }}
    />,
  );
  expect(await screen.findByText(broken)).toBeInTheDocument();
  expect(menu().getByRole("row", { name: "Suivi" })).toBeInTheDocument();
});

it("une page demande un ton inconnu : la notification s’affiche en information", async () => {
  render(
    <main>
      <p>Alfred</p>
      <NotificationCenter />
    </main>,
  );
  await handleFrameRequest({ kind: "page", module: "suivi", reference: "suivi/taches" }, "shell.notify", {
    title: "Rapport prêt",
    tone: "neutral",
  });
  expect(useNotifications.getState().items[0]).toMatchObject({ title: "Rapport prêt", tone: "info" });
  expect(screen.getByText("Alfred")).toBeInTheDocument();
});

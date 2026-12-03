import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Sidebar, AppShell as SocleShell } from "socle-ui";
import { beforeEach, expect, it, vi } from "vitest";
import type { ResolvedPage, Snapshot } from "../lib/types";
import { useSectionFrame } from "./AppShell";
import { setAgentPageBar } from "./agentPageBar";
import { useShell } from "./store";
import type { PageToolsRenderer } from "./types";

vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

const native = vi.hoisted(() => ({ inTauri: false }));
vi.mock("../lib/native", () => ({
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
  frameBase: (base: string) => base,
  get inTauri() {
    return native.inTauri;
  },
}));

function page(id: string, title: string): ResolvedPage {
  return {
    reference: `suivi/${id}`,
    module: "suivi",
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
  };
}

const pages = [page("taches", "Tâches"), page("notes", "Notes")];

beforeEach(() => {
  const snapshot: Snapshot = {
    path: "/espace",
    name: "Espace",
    accent: null,
    sections: [
      { id: "suivi/principal", module: "suivi", label: "Suivi", icon: null, color: null, hidden: false, pages },
    ],
    settingsPages: [],
    modules: [],
    functions: [],
    bindings: {},
    problems: [],
    layout: { sections: [] },
  };
  useShell.setState({ snapshot, activeTab: {} });
});

function Harness({ tools }: { tools?: PageToolsRenderer }) {
  const frame = useSectionFrame({ title: "Suivi", sectionId: "suivi/principal", pages, renderPageTools: tools });
  return (
    <SocleShell
      sidebar={
        <Sidebar
          selectedId="s"
          onSelectionChange={() => undefined}
          account={<Sidebar.Account name="A" onSettings={() => undefined} />}
        >
          <Sidebar.Item id="s" icon={<span />} label="Suivi" />
        </Sidebar>
      }
      pageTitle={frame.pageTitle}
      views={frame.views}
      activeView={frame.activeView}
      onViewChange={frame.onViewChange}
      actions={frame.actions}
    >
      {frame.main}
    </SocleShell>
  );
}

it("montre les pages de la section en vues de la barre du haut, après son titre", () => {
  render(<Harness />);
  const bar = screen.getByRole("banner");
  const tablist = within(bar).getByRole("tablist");
  expect(
    within(tablist)
      .getAllByRole("tab")
      .map((tab) => tab.textContent),
  ).toEqual(["Tâches", "Notes"]);
  const heading = within(bar).getByRole("heading", { level: 1, name: "Suivi" });
  expect(heading.compareDocumentPosition(tablist) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

it("place les outils de la page avant la cloche du centre de notifications", () => {
  render(<Harness tools={() => <button type="button">Corriger l’interface</button>} />);
  const bar = screen.getByRole("banner");
  const tool = within(bar).getByRole("button", { name: "Corriger l’interface" });
  const bell = within(bar).getByRole("button", { name: /notification/i });
  expect(tool.compareDocumentPosition(bell) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

const agent = { ...page("questions", "Questions"), missing: false, agent: { instruction: "Réponds.", functions: [] } };

function AgentHarness() {
  const frame = useSectionFrame({
    title: "Suivi",
    sectionId: "suivi/principal",
    pages: [agent],
    renderAgentPage: { main: () => <p>Conversation</p>, detail: () => null },
    renderPageTools: () => <button type="button">Corriger l’interface</button>,
    pageActions: () => [{ id: "page-rename", label: "Renommer l’onglet…", onPress: () => undefined }],
  });
  return <div>{frame.actions}</div>;
}

it("garde la cible, la fenêtre et le « … » sur une page agent, avec les actions de sa conversation", async () => {
  native.inTauri = true;
  const retire = setAgentPageBar(agent.reference, {
    title: "Ma question",
    actions: [{ id: "new", label: "Nouvelle conversation", icon: <span />, onPress: () => undefined }],
  });
  render(<AgentHarness />);
  const names = screen.getAllByRole("button").map((button) => button.getAttribute("aria-label") ?? button.textContent);
  expect(names.slice(0, 4)).toEqual([
    "Nouvelle conversation",
    "Plus d'actions",
    "Ouvrir dans une nouvelle fenêtre",
    "Corriger l’interface",
  ]);
  expect(names[4]).toMatch(/notification/i);
  await userEvent.click(screen.getByRole("button", { name: "Plus d'actions" }));
  expect(await screen.findByRole("menuitem", { name: "Renommer l’onglet…" })).toBeTruthy();
  retire();
  native.inTauri = false;
});

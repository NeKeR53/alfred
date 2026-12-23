import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
// Le magasin de la coquille lit le thème du système à son chargement ; jsdom n’a pas `matchMedia`.
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke, onNativeEvent } from "../../lib/native";
import { useAgentPreferences } from "../agent/panel/agentPreferences";
import { useAgents } from "../agent/store";
import { renderSections } from "../space/sections.test-helper";
import { useAgentsRubric } from "./AgentsRubric";

const renderAgents = () => renderSections(useAgentsRubric, "Agents");
let settings: Array<Record<string, unknown>>;
let settingsFail: boolean;
const lastSetting = (key: string) => settings.filter((item) => item.key === key).at(-1)?.value;

beforeEach(() => {
  settings = [];
  settingsFail = false;
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  useAgents.setState({ ready: true, headers: [], defaults: { provider: "claude", autonomy: "ask", models: {} } });
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: null, textEditor: null },
    status: "ready",
  });
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    if (command === "settings.set") {
      if (settingsFail) throw new Error("Disque plein.");
      settings.push(args);
    }
    if (command === "roster.list") return new Promise(() => {});
    return null;
  });
});

it("règle ce qu’un nouvel agent fait sans demander par trois dessins, et rétablit après un échec", async () => {
  const user = userEvent.setup();
  renderAgents();
  const group = await screen.findByRole("radiogroup", { name: "Un nouvel agent est" });
  expect(within(group).getAllByRole("radio")).toHaveLength(3);
  expect(within(group).getByRole("radio", { name: /Libre dans ses dossiers/ })).toBeChecked();
  await user.click(within(group).getByRole("radio", { name: /Il demande tout/ }));
  await waitFor(() => expect(lastSetting("agents.defaults")).toMatchObject({ autonomy: "strict" }));

  settingsFail = true;
  await user.click(within(group).getByRole("radio", { name: /Libre partout/ }));
  await waitFor(() => expect(useAgents.getState().defaults.autonomy).toBe("strict"));
  await waitFor(() => expect(within(group).getByRole("radio", { name: /Il demande tout/ })).toBeChecked());
});

it("la pause avant de repartir à neuf se glisse d’un cran à l’autre", async () => {
  const user = userEvent.setup();
  renderAgents();
  const slider = await screen.findByRole("slider", { name: /Il repart à neuf/ });
  const before = slider.getAttribute("aria-valuetext");
  slider.focus();
  await user.keyboard("{ArrowRight}");
  await waitFor(() => expect(lastSetting("agents.sessionHours")).toBeTypeOf("number"));
  expect([1, 3, 6, 12, 24]).toContain(lastSetting("agents.sessionHours"));
  expect(slider.getAttribute("aria-valuetext")).not.toBe(before);
});

it("s’affiche sans les fiches de l’espace ; aucune section vide pour les conversations archivées", async () => {
  renderAgents();
  expect(await screen.findByRole("button", { name: /^Alfred/ })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Nouvel agent" })).toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "Conversations archivées" })).toBeNull();
});

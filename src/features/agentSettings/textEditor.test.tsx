import { screen, waitFor } from "@testing-library/react";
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
import { renderSections } from "../space/sections.test-helper";
import { useTextEditorSection, validateTextEditorCommand } from "./textEditor";

let settings: Array<Record<string, unknown>>;
const lastSetting = (key: string) => settings.filter((item) => item.key === key).at(-1)?.value;

beforeEach(() => {
  settings = [];
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: null, textEditor: null },
    status: "idle",
  });
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    if (command === "settings.set") settings.push(args);
    return null;
  });
});

it("active l’éditeur de texte, enregistre une commande valide, puis le désactive", async () => {
  const user = userEvent.setup();
  renderSections(() => [useTextEditorSection()], "Atelier");
  expect(screen.queryByRole("textbox", { name: "Commande de lancement" })).toBeNull();
  await user.click(await screen.findByRole("switch", { name: "Activer l’éditeur de texte" }));
  const input = await screen.findByRole("textbox", { name: "Commande de lancement" });
  await waitFor(() => expect(input).toBeEnabled());
  await user.type(input, "code{Enter}");
  expect(await screen.findByText("Ajoutez {{directory}} pour transmettre le dossier à l’éditeur.")).toBeInTheDocument();
  expect(lastSetting("agents.textEditor")).toBeUndefined();
  await user.clear(input);
  await user.type(input, 'code -n "{{{{directory}}"{Enter}');
  await waitFor(() => expect(lastSetting("agents.textEditor")).toEqual({ command: 'code -n "{{directory}}"' }));
  await user.click(screen.getByRole("switch", { name: "Activer l’éditeur de texte" }));
  await waitFor(() => expect(lastSetting("agents.textEditor")).toBeNull());
  await waitFor(() => expect(screen.queryByRole("textbox", { name: "Commande de lancement" })).toBeNull());
});

it("valide la commande de l’éditeur comme OneApp", () => {
  expect(validateTextEditorCommand("")).toBe("Saisissez la commande de lancement de l’éditeur.");
  expect(validateTextEditorCommand('code "{{directory}}')).toBe("Fermez les guillemets de la commande de l’éditeur.");
  expect(validateTextEditorCommand('code "{{directory}}"')).toBeUndefined();
});

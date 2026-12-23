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

const editor = (name: string) => screen.getByRole("radio", { name });

it("choisit un éditeur connu d’un clic, ou écrit sa commande ; une commande vide le retire", async () => {
  const user = userEvent.setup();
  renderSections(() => [useTextEditorSection()], "Atelier");
  // Aucun éditeur choisi : rien n’est supposé.
  for (const name of ["VS Code", "Zed", "Une commande"]) expect(editor(name)).not.toBeChecked();
  await user.click(editor("Zed"));
  await waitFor(() => expect(lastSetting("agents.textEditor")).toEqual({ command: 'zed "{{directory}}"' }));
  expect(editor("Zed")).toBeChecked();

  await user.click(editor("Une commande"));
  const input = await screen.findByRole("textbox", { name: "Une commande" });
  // Rien n’est changé tant que rien n’est écrit.
  expect(input).toHaveValue('zed "{{directory}}"');
  expect(settings.filter((item) => item.key === "agents.textEditor")).toHaveLength(1);
  await user.clear(input);
  await user.type(input, "code{Enter}");
  expect(await screen.findByText("Ajoutez {{directory}} pour transmettre le dossier à l’éditeur.")).toBeInTheDocument();
  await user.clear(input);
  await user.type(input, 'code -n "{{{{directory}}"{Enter}');
  await waitFor(() => expect(lastSetting("agents.textEditor")).toEqual({ command: 'code -n "{{directory}}"' }));
  await user.clear(input);
  await user.type(input, "{Enter}");
  await waitFor(() => expect(lastSetting("agents.textEditor")).toBeNull());
});

it("une commande écrite avant reste telle quelle", () => {
  useAgentPreferences.setState((state) => ({
    values: { ...state.values, textEditor: { command: 'subl "{{directory}}"' } },
  }));
  renderSections(() => [useTextEditorSection()], "Atelier");
  expect(editor("Une commande")).toBeChecked();
  expect(screen.getByRole("textbox", { name: "Une commande" })).toHaveValue('subl "{{directory}}"');
});

it("valide la commande de l’éditeur comme OneApp", () => {
  expect(validateTextEditorCommand("")).toBe("Saisissez la commande de lancement de l’éditeur.");
  expect(validateTextEditorCommand('code "{{directory}}')).toBe("Fermez les guillemets de la commande de l’éditeur.");
  expect(validateTextEditorCommand('code "{{directory}}"')).toBeUndefined();
});

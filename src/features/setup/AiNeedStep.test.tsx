import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { renderWithSocle } from "../space/sections.test-helper";
import { AiNeedStep, describeAiStep } from "./AiNeedStep";
import type { AiSetupStep, ModuleSetup } from "./api";
import { flowSteps, SETTINGS } from "./flow";

function step(extra: Partial<AiSetupStep> = {}): AiSetupStep {
  return {
    key: "reunions/ai:ocr",
    module: "reunions",
    capability: "ocr",
    label: "Lecture du texte des images",
    help: "Pour lire les slides partagées.",
    optional: false,
    state: "missing",
    via: "none",
    provider: null,
    model: null,
    host: null,
    service: null,
    localReady: false,
    localInstallable: true,
    publisher: { host: "ia.editeur.example", model: "paddle" },
    recommended: null,
    general: { provider: null, host: null, model: null },
    choice: { mode: "auto", baseUrl: "", model: "", hasKey: false },
    ...extra,
  };
}

/** Le modèle local de l’OCR, absent. */
const ocrLocal = {
  capability: "ocr",
  available: true,
  options: [
    { id: "PP-OCRv6", label: "PP-OCR (50 langues)", bytes: 31457280, installed: false, recommended: true, summary: "" },
  ],
  current: "PP-OCRv6",
  wanted: null,
  downloading: null,
  error: null,
  damaged: null,
  serving: null,
  removable: false,
};

const setup = (ai: AiSetupStep[]): ModuleSetup => ({
  module: "reunions",
  name: "Réunions",
  description: "",
  welcome: "",
  installed: true,
  ready: false,
  steps: [],
  aiSteps: ai,
});

const snapshot = { modules: [], sections: [], templates: [], menu: [] } as unknown as Snapshot;

beforeEach(() => {
  vi.mocked(invoke).mockReset();
});

it("ne demande rien quand le service IA d’Alfred couvre la capacité", () => {
  const covered = step({ state: "ready", via: "service", provider: "managed", model: "paddle", service: "Service IA" });
  // Couvert : pas d’étape des réglages pour lui ; à choisir : l’étape des réglages le montre.
  expect(flowSteps(setup([covered]), snapshot).ids).not.toContain(SETTINGS);
  expect(flowSteps(setup([step()]), snapshot).models.map((model) => model.key)).toEqual(["reunions/ai:ocr"]);
  expect(flowSteps(setup([step()]), snapshot).ids).toContain(SETTINGS);
  expect(describeAiStep(covered)).toBe("Service IA s’en charge (modèle paddle).");
});

it("propose le modèle local et la configuration, même si le cœur ne répond jamais", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  const changed = vi.fn();
  renderWithSocle(<AiNeedStep step={step()} moduleName="Réunions" onChanged={changed} />);
  expect(screen.getByRole("button", { name: "Pour lire les slides partagées." })).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Télécharger le modèle sur cet ordinateur" }));
  // L’appel attend : l’étape reste là, l’autre choix aussi.
  expect(screen.getByRole("button", { name: "Configurer…" })).toBeInTheDocument();
  expect(changed).not.toHaveBeenCalled();
});

it("montre le modèle recommandé par l’éditeur et où partent les données", () => {
  const recommended = step({
    state: "ready",
    via: "recommended",
    provider: "remote",
    model: "pixtral-large",
    host: "api.mistral.ai",
    recommended: { mode: "remote", host: "api.mistral.ai", model: "pixtral-large", usable: true },
  });
  expect(flowSteps(setup([recommended]), snapshot).models.map((model) => model.key)).toEqual(["reunions/ai:ocr"]);
  renderWithSocle(<AiNeedStep step={recommended} moduleName="Réunions" onChanged={() => {}} />);
  expect(
    screen.getByText(
      /Ce module utilise pixtral-large chez api\.mistral\.ai, recommandé par son éditeur : vos données y sont envoyées/,
    ),
  ).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Changer…" })).toBeInTheDocument();
});

it("remplace la recommandation par une API : liste des modèles, essai, puis rangement pour ce module", async () => {
  const user = userEvent.setup();
  const calls: { command: string; args: unknown }[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "ai.localModels") return { models: [ocrLocal] };
    if (command === "ai.listModels") return { ok: true, models: ["pixtral-12b", "pixtral-large"], filtered: true };
    if (command === "ai.testProvider") return { ok: true, message: "ok" };
    if (command === "ai.setModuleProvider") return { steps: [] };
    throw new Error(command);
  });
  const changed = vi.fn();
  const recommended = step({
    recommended: { mode: "remote", host: "ia.editeur.example", model: "ocr-pro", usable: true },
  });
  renderWithSocle(<AiNeedStep step={recommended} moduleName="Réunions" onChanged={changed} />);
  await user.click(screen.getByRole("button", { name: "Configurer…" }));
  let dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByRole("radio", { name: /Comme proposé par le module/ })).toBeInTheDocument();
  expect(within(dialog).getByRole("radio", { name: /Sur cet ordinateur/ })).toBeInTheDocument();
  await user.click(within(dialog).getByRole("radio", { name: /Par une API/ }));
  await user.click(within(dialog).getByRole("button", { name: "Continuer" }));
  // Fournisseur, adresse, clé.
  dialog = await screen.findByRole("dialog", { name: /: API$/ });
  await user.click(within(dialog).getByRole("button", { name: /Fournisseur/ }));
  await user.click(await screen.findByRole("option", { name: "Mistral" }));
  await user.type(within(dialog).getByLabelText(/Clé API/), "sk-test");
  await user.click(within(dialog).getByRole("button", { name: "Continuer" }));
  // Le modèle, dans la liste de l’API.
  dialog = await screen.findByRole("dialog", { name: /: modèle$/ });
  await user.type(within(dialog).getByRole("combobox", { name: /Modèle/ }), "pixtral-l");
  await user.click(await screen.findByRole("option", { name: "pixtral-large" }));
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(changed).toHaveBeenCalled());
  const commands = calls.map((call) => call.command);
  expect(commands.indexOf("ai.listModels")).toBeLessThan(commands.indexOf("ai.testProvider"));
  expect(commands.indexOf("ai.testProvider")).toBeLessThan(commands.indexOf("ai.setModuleProvider"));
  expect(calls.find((call) => call.command === "ai.listModels")?.args).toMatchObject({
    capability: "ocr",
    module: "reunions",
    baseUrl: "https://api.mistral.ai/v1",
    key: "sk-test",
  });
  expect(calls.find((call) => call.command === "ai.setModuleProvider")?.args).toMatchObject({
    module: "reunions",
    capability: "ocr",
    mode: "remote",
    remote: { baseUrl: "https://api.mistral.ai/v1", model: "pixtral-large" },
    key: "sk-test",
  });
});

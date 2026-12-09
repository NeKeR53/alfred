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
import { flowSteps } from "./SetupFlow";

function step(extra: Partial<AiSetupStep> = {}): AiSetupStep {
  return {
    key: "reunions/ai:ocr",
    module: "reunions",
    capability: "ocr",
    label: "Lecture des images (OCR)",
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
    choice: { mode: "auto", baseUrl: "", model: "", hasKey: false },
    ...extra,
  };
}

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
  expect(flowSteps(setup([covered]), snapshot, undefined).ids).not.toContain("ia:reunions/ai:ocr");
  expect(flowSteps(setup([step()]), snapshot, undefined).ids).toContain("ia:reunions/ai:ocr");
  expect(describeAiStep(covered)).toBe("Service IA s’en charge (modèle paddle).");
});

it("propose le modèle local, le service de l’éditeur et mon service, même si le cœur ne répond jamais", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  const changed = vi.fn();
  renderWithSocle(<AiNeedStep step={step()} moduleName="Réunions" onChanged={changed} />);
  expect(screen.getByText("Pour lire les slides partagées.")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Service de l’éditeur (ia.editeur.example)" }));
  // L’appel attend : l’étape reste là, les autres choix aussi.
  expect(screen.getByRole("button", { name: "Télécharger le modèle sur cet ordinateur" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Mon propre service…" })).toBeInTheDocument();
  expect(changed).not.toHaveBeenCalled();
});

it("essaie mon service avant de l’enregistrer pour ce module", async () => {
  const user = userEvent.setup();
  const calls: { command: string; args: unknown }[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "ai.testProvider") return { ok: true, message: "ok" };
    if (command === "ai.setModuleProvider") return { steps: [] };
    throw new Error(command);
  });
  const changed = vi.fn();
  renderWithSocle(<AiNeedStep step={step()} moduleName="Réunions" onChanged={changed} />);
  await user.click(screen.getByRole("button", { name: "Mon propre service…" }));
  const dialog = await screen.findByRole("dialog");
  await user.type(within(dialog).getByRole("textbox", { name: /Adresse du service/ }), "https://ia.example");
  await user.type(within(dialog).getByRole("textbox", { name: /Modèle/ }), "qwen2.5-vl");
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(changed).toHaveBeenCalled());
  expect(calls.map((call) => call.command)).toEqual(["ai.testProvider", "ai.setModuleProvider"]);
  expect(calls[1].args).toMatchObject({
    module: "reunions",
    capability: "ocr",
    mode: "remote",
    remote: { model: "qwen2.5-vl" },
  });
});

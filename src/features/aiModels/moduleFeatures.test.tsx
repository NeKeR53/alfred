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

import { invoke, onNativeEvent } from "../../lib/native";
import { forgetLastKnown } from "../../shell/lastKnown";
import type { AiSetupStep } from "../setup/api";
import { renderSections } from "../space/sections.test-helper";
import type { ModuleProviders } from "./api";
import { useModuleFeaturesSection } from "./moduleFeatures";

let modules: ModuleProviders["modules"];
let calls: { command: string; args: Record<string, unknown> }[];
const show = () => renderSections(() => [useModuleFeaturesSection("reunions")], "Réunions");

beforeEach(() => {
  forgetLastKnown();
  calls = [];
  modules = [];
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args: (args ?? {}) as Record<string, unknown> });
    if (command === "ai.localModels") return { models: [] };
    if (command === "ai.moduleProviders") return { modules };
    if (command === "ai.setModuleProvider") return { steps: [] };
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("une lecture refusée se dit, jamais comme un module sans IA", async () => {
  vi.mocked(invoke).mockRejectedValue(new Error("le cœur a refusé"));
  show();
  expect(await screen.findByText("Les modèles des modules n’ont pas pu être lus")).toBeInTheDocument();
});

it("un module recommande son modèle ; on le voit, avec la raison, et on peut le remplacer", async () => {
  const user = userEvent.setup();
  const step: AiSetupStep = {
    key: "reunions/ai:transcription",
    module: "reunions",
    capability: "transcription",
    label: "Transcription des réunions",
    help: "",
    optional: false,
    state: "ready",
    via: "recommended",
    provider: "remote",
    model: "whisper-large-v3",
    host: "api.groq.com",
    service: null,
    localReady: false,
    localInstallable: false,
    publisher: null,
    recommended: { mode: "remote", host: "api.groq.com", model: "whisper-large-v3", usable: true },
    general: { provider: "local", host: null, model: null },
    choice: { mode: "auto", baseUrl: "", model: "", hasKey: false },
  };
  modules = [{ module: "reunions", name: "Réunions", steps: [step], warnings: [] }];
  show();
  // Ce que conseille le module est choisi, et se nomme.
  expect(await screen.findByRole("radio", { name: "Conseillé" })).toBeChecked();
  expect(screen.queryByRole("radio", { name: "Ici" })).toBeNull();
  await user.click(screen.getByRole("button", { name: /whisper-large-v3/ }));
  await user.click(await screen.findByRole("menuitem", { name: "Autre modèle…" }));
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByRole("radio", { name: /Comme proposé par le module/ })).toBeChecked();
  expect(within(dialog).getByText(/vos données y sont envoyées/)).toBeInTheDocument();
  await user.click(within(dialog).getByRole("radio", { name: /Comme le réglage général/ }));
  await user.click(within(dialog).getByRole("button", { name: "Continuer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.setModuleProvider")?.args).toEqual({
      module: "reunions",
      capability: "transcription",
      mode: "capability",
    }),
  );
});

it("un module sans choix à lui suit le réglage général et le nomme : Parakeet Ultra, jamais un Whisper", async () => {
  const user = userEvent.setup();
  const step: AiSetupStep = {
    key: "reunions/ai:transcription",
    module: "reunions",
    capability: "transcription",
    label: "Transcription",
    help: "",
    optional: false,
    state: "ready",
    via: "capability",
    provider: "local",
    model: "Parakeet Ultra",
    host: null,
    service: null,
    localReady: true,
    localInstallable: false,
    publisher: null,
    recommended: null,
    general: { provider: "local", host: null, model: "Parakeet Ultra" },
    choice: { mode: "auto", baseUrl: "", model: "", hasKey: false },
  };
  modules = [{ module: "reunions", name: "Réunions", steps: [step], warnings: [] }];
  show();
  expect(await screen.findByRole("radio", { name: "Comme partout" })).toBeChecked();
  await user.click(screen.getByRole("button", { name: /Parakeet Ultra/ }));
  await user.click(await screen.findByRole("menuitem", { name: "Autre modèle…" }));
  const dialog = await screen.findByRole("dialog");
  const general = within(dialog).getByRole("radio", { name: /Comme le réglage général \(Parakeet Ultra\)/ });
  expect(general).toBeChecked();
  expect(within(dialog).getByText("Aujourd’hui : Parakeet Ultra, sur cet ordinateur.")).toBeInTheDocument();
  expect(within(dialog).queryByText(/Whisper|par défaut/)).not.toBeInTheDocument();
  await user.click(within(dialog).getByRole("button", { name: "Annuler" }));

  // « Ici » s’enregistre d’un clic ; « En ligne » demande d’abord le service, et y renoncer ne change rien.
  await user.click(screen.getByRole("radio", { name: "Ici" }));
  await waitFor(() =>
    expect(calls.filter((call) => call.command === "ai.setModuleProvider").map((call) => call.args)).toEqual([
      { module: "reunions", capability: "transcription", mode: "local" },
    ]),
  );
  await user.click(screen.getByRole("radio", { name: "En ligne" }));
  await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Annuler" }));
  await waitFor(() => expect(screen.getByRole("radio", { name: "Comme partout" })).toBeChecked());
  expect(calls.filter((call) => call.command === "ai.setModuleProvider")).toHaveLength(1);
});

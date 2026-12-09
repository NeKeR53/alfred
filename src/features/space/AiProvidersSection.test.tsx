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
import { type AiProvider, type AiProviders, useAiProvidersSection } from "./AiProvidersSection";
import { pressRowAction, renderSections } from "./sections.test-helper";

const local = { available: true, ready: false, status: "missing", sizeMb: 30, model: "PP-OCRv6" };

function provider(capability: string, label: string, extra: Partial<AiProvider> = {}): AiProvider {
  return {
    capability,
    label,
    mode: "auto",
    baseUrl: "",
    model: "",
    voice: "",
    hasKey: false,
    effective: "local",
    service: null,
    local,
    ...extra,
  };
}

let state: AiProviders;
let calls: { command: string; args: unknown }[];

beforeEach(() => {
  calls = [];
  state = {
    service: { name: "Service IA de l’entreprise", host: "ia.entreprise.example" },
    providers: [
      provider("transcription", "Transcription de la parole", {
        effective: "managed",
        service: { name: "Service IA de l’entreprise", model: "whisper-large-v3", ready: true },
      }),
      provider("ocr", "Lecture des images (OCR)"),
      provider("vision", "Compréhension des images", { local: { ...local, available: false } }),
    ],
  };
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "ai.providers") return state;
    if (command === "ai.testProvider") return { ok: true, message: "ia.example répond : le modèle « m » est prêt." };
    if (command === "ai.setProvider") {
      const values = args as {
        capability: string;
        mode: AiProvider["mode"];
        remote?: { baseUrl: string; model: string };
      };
      const current = state.providers.find((item) => item.capability === values.capability) as AiProvider;
      return {
        ...current,
        mode: values.mode,
        baseUrl: values.remote?.baseUrl ?? "",
        model: values.remote?.model ?? "",
        hasKey: true,
        effective: values.mode === "remote" ? "remote" : current.effective,
      };
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("dit où tourne chaque capacité : le service d’Alfred, cet ordinateur, ou rien", async () => {
  renderSections(() => [useAiProvidersSection()]);
  expect(await screen.findByText("Service IA de l’entreprise, modèle whisper-large-v3.")).toBeInTheDocument();
  expect(
    screen.getByText("Sur cet ordinateur, une fois son modèle téléchargé (Général → Modèles locaux)."),
  ).toBeInTheDocument();
  expect(screen.getByText("Aucun modèle sur cet ordinateur : choisissez un service.")).toBeInTheDocument();
  expect(screen.getByText(/Par défaut, Service IA de l’entreprise \(ia\.entreprise\.example\)/)).toBeInTheDocument();
});

it("essaie mon propre service avant de l’enregistrer, et n’envoie la clé que si elle est saisie", async () => {
  const user = userEvent.setup();
  renderSections(() => [useAiProvidersSection()]);
  await screen.findByText("Aucun modèle sur cet ordinateur : choisissez un service.");
  await pressRowAction(user, "Compréhension des images", "Modifier…");
  const dialog = await screen.findByRole("dialog");
  // Pas de modèle local pour la vision : le choix n’est pas proposé.
  expect(within(dialog).queryByRole("radio", { name: /Sur cet ordinateur/ })).not.toBeInTheDocument();
  await user.click(within(dialog).getByRole("radio", { name: /Mon propre service/ }));
  await user.type(within(dialog).getByRole("textbox", { name: /Adresse du service/ }), "https://ia.example");
  await user.type(within(dialog).getByRole("textbox", { name: /Modèle/ }), "qwen2.5-vl");
  await user.type(within(dialog).getByLabelText(/Clé API/), "sk-test");
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(calls.some((call) => call.command === "ai.setProvider")).toBe(true));
  const tested = calls.findIndex((call) => call.command === "ai.testProvider");
  const saved = calls.findIndex((call) => call.command === "ai.setProvider");
  expect(tested).toBeGreaterThan(-1);
  expect(tested).toBeLessThan(saved);
  expect(calls[saved].args).toMatchObject({
    capability: "vision",
    mode: "remote",
    remote: { baseUrl: "https://ia.example", model: "qwen2.5-vl" },
    key: "sk-test",
  });
  expect(await screen.findByText("Mon service : ia.example, modèle qwen2.5-vl.")).toBeInTheDocument();
});

it("garde la modale ouverte quand le service refuse", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ai.providers") return state;
    if (command === "ai.testProvider") return { ok: false, message: "ia.example refuse l’accès (401 Unauthorized)." };
    throw new Error(`Commande inattendue : ${command}`);
  });
  renderSections(() => [useAiProvidersSection()]);
  await screen.findByText("Aucun modèle sur cet ordinateur : choisissez un service.");
  await pressRowAction(user, "Compréhension des images", "Modifier…");
  const dialog = await screen.findByRole("dialog");
  await user.click(within(dialog).getByRole("radio", { name: /Mon propre service/ }));
  await user.type(within(dialog).getByRole("textbox", { name: /Adresse du service/ }), "https://ia.example");
  await user.type(within(dialog).getByRole("textbox", { name: /Modèle/ }), "m");
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  expect(await within(dialog).findByText(/refuse l’accès \(401/)).toBeInTheDocument();
  expect(screen.getByRole("dialog")).toBeInTheDocument();
});

it("s’affiche quand même si le cœur ne répond jamais", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  renderSections(() => [useAiProvidersSection()]);
  expect(await screen.findByRole("heading", { name: "Modèles d’IA" })).toBeInTheDocument();
  expect(screen.getByText(/Chaque capacité tourne sur cet ordinateur/)).toBeInTheDocument();
});

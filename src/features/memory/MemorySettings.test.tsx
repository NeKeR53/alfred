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
import { pickOption, pressRowAction, renderSections } from "../space/sections.test-helper";
import { describeMemory, type MemoryModel, type MemoryOverview, type MemoryPatch } from "./api";
import { useMemorySections } from "./MemorySettings";

let overview: MemoryOverview;
let model: MemoryModel;
let calls: { command: string; args: unknown }[];

/** Ce que ferait le cœur : la règle de résolution appliquée à chaque source. */
function resolve(next: MemoryOverview): MemoryOverview {
  const { settings } = next;
  return {
    ...next,
    sources: next.sources.map((source) => {
      const mode = settings.modules[source.id] ?? "herite";
      const active = !settings.paused && (mode === "toujours" || (mode === "herite" && settings.enabled));
      return { ...source, mode, active };
    }),
  };
}

beforeEach(() => {
  calls = [];
  overview = resolve({
    settings: { enabled: false, paused: false, folder: null, modules: {}, rawDays: 90 },
    folder: "/Users/alex/Documents/Alfred/Memoire",
    defaultFolder: "/Users/alex/Documents/Alfred/Memoire",
    folderExists: false,
    sources: [
      { id: "reunions", name: "Réunions", mode: "herite", active: false },
      { id: "finances", name: "Finances", mode: "herite", active: false },
      { id: "agent", name: "Notes de l’agent", mode: "herite", active: false },
    ],
    status: {
      indexing: false,
      consolidating: false,
      files: 0,
      indexedAt: null,
      consolidatedAt: null,
      error: null,
      semanticError: null,
      writerError: null,
    },
  });
  model = {
    mode: "auto",
    baseUrl: "",
    model: "",
    hasKey: false,
    via: "none",
    ready: false,
    host: null,
    effectiveModel: null,
    service: null,
  };
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "memory.overview") return overview;
    if (command === "memory.model") return model;
    if (command === "memory.update") {
      const patch = args as MemoryPatch;
      const settings = { ...overview.settings, modules: { ...overview.settings.modules } };
      if (patch.enabled !== undefined) settings.enabled = patch.enabled;
      if (patch.paused !== undefined) settings.paused = patch.paused;
      if (patch.rawDays !== undefined) settings.rawDays = patch.rawDays;
      if (patch.module && patch.mode) {
        if (patch.mode === "herite") delete settings.modules[patch.module];
        else settings.modules[patch.module] = patch.mode;
      }
      overview = resolve({ ...overview, settings });
      return overview;
    }
    if (command === "ai.testProvider") return { ok: true, message: "ia.example répond." };
    if (command === "memory.setModel") {
      const values = args as { mode: string; remote?: { baseUrl: string; model: string } };
      model = {
        ...model,
        mode: "remote",
        baseUrl: values.remote?.baseUrl ?? "",
        model: values.remote?.model ?? "",
        via: "module",
        ready: true,
        host: "ia.example",
        effectiveModel: values.remote?.model ?? null,
      };
      return model;
    }
    if (command === "memory.forget") return { removed: 2 };
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("dit que la mémoire est désactivée par défaut, et sans modèle les synthèses se font sans rédaction", async () => {
  renderSections(useMemorySections);
  expect(await screen.findByText(/Désactivée : rien n’est noté\./)).toBeInTheDocument();
  expect(screen.getByText(/Aucun modèle de langage : les synthèses se font sans rédaction/)).toBeInTheDocument();
  expect(screen.getByText("Sans rédaction")).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: "Mémoire activée" })).not.toBeChecked();
});

it("active la mémoire partout puis exclut un module", async () => {
  const user = userEvent.setup();
  renderSections(useMemorySections);
  await user.click(await screen.findByRole("switch", { name: "Mémoire activée" }));
  expect(await screen.findByText(/Activée partout\./)).toBeInTheDocument();
  await pickOption(user, "Finances", "Jamais");
  expect(await screen.findByText(/Activée partout, sauf Finances\./)).toBeInTheDocument();
  expect(calls.filter((call) => call.command === "memory.update").map((call) => call.args)).toEqual([
    { enabled: true },
    { module: "finances", mode: "jamais" },
  ]);
});

it("active la mémoire pour un seul module, sans l’interrupteur global", async () => {
  const user = userEvent.setup();
  renderSections(useMemorySections);
  await screen.findByText(/Désactivée/);
  await pickOption(user, "Réunions", "Toujours");
  expect(await screen.findByText(/Activée pour Réunions\./)).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: "Mémoire activée" })).not.toBeChecked();
});

it("essaie le modèle de consolidation avant de l’enregistrer, sous son propre réglage", async () => {
  const user = userEvent.setup();
  renderSections(useMemorySections);
  await screen.findByText("Sans rédaction");
  await pressRowAction(user, "Modèle de consolidation", "Modifier…");
  const dialog = await screen.findByRole("dialog");
  // Aucun modèle de langage sur cet ordinateur : le choix n’est pas proposé.
  expect(within(dialog).queryByRole("radio", { name: /Sur cet ordinateur/ })).not.toBeInTheDocument();
  await user.click(within(dialog).getByRole("radio", { name: /Mon propre service/ }));
  await user.type(within(dialog).getByRole("textbox", { name: /Adresse du service/ }), "https://ia.example/v1");
  await user.type(within(dialog).getByRole("textbox", { name: /Modèle/ }), "petit-modele");
  await user.type(within(dialog).getByLabelText(/Clé API/), "sk-test");
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(calls.some((call) => call.command === "memory.setModel")).toBe(true));
  const tested = calls.find((call) => call.command === "ai.testProvider");
  expect(tested?.args).toMatchObject({ capability: "llm", module: "_memoire", mode: "remote", model: "petit-modele" });
  expect(calls.find((call) => call.command === "memory.setModel")?.args).toMatchObject({
    mode: "remote",
    remote: { baseUrl: "https://ia.example/v1", model: "petit-modele" },
    key: "sk-test",
  });
  expect(await screen.findByText("Mon service : ia.example, modèle petit-modele.")).toBeInTheDocument();
});

it("résume l’état de la mémoire en une phrase", () => {
  const paused = { ...overview, settings: { ...overview.settings, enabled: true, paused: true } };
  expect(describeMemory(paused)).toBe("En pause : rien n’est noté.");
});

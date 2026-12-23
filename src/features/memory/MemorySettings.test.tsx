import { screen } from "@testing-library/react";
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
import { useShell } from "../../shell/store";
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
    settings: { enabled: false, paused: false, folder: null, modules: {}, files: [], rawDays: 90 },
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
  expect(screen.getByText(/Aucun modèle de langage : les synthèses sont de simples listes/)).toBeInTheDocument();
  expect(screen.getByText("Listes simples")).toBeInTheDocument();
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

it("renvoie le choix du modèle de consolidation à Modèles, sur l’onglet Voir, entendre, chercher", async () => {
  const user = userEvent.setup();
  renderSections(useMemorySections);
  await screen.findByText("Listes simples");
  await pressRowAction(user, "Modèle du rangement", "Modifier dans Modèles…");
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(Object.values(useShell.getState().activeTab)).toContain("modeles:autres");
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

it("résume l’état de la mémoire en une phrase", () => {
  const paused = { ...overview, settings: { ...overview.settings, enabled: true, paused: true } };
  expect(describeMemory(paused)).toBe("En pause : rien n’est noté.");
});

it("replie le réglage par module et le rangement sous « Avancé »", async () => {
  const user = userEvent.setup();
  renderSections(useMemorySections, "Mémoire", { fold: true });
  const advanced = await screen.findByRole("button", { name: "Avancé" });
  expect(screen.queryByRole("heading", { name: "Rangement quotidien" })).toBeNull();
  await user.click(advanced);
  expect(await screen.findByRole("heading", { name: "Par module" })).toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Rangement quotidien" })).toBeInTheDocument();
});

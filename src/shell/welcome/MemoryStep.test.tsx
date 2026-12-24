import { screen, waitFor } from "@testing-library/react";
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

import type { MemoryModel, MemoryOverview, MemoryPatch } from "../../features/memory/api";
import { renderWithSocle } from "../../features/space/sections.test-helper";
import { invoke, onNativeEvent } from "../../lib/native";
import { MemoryStep } from "./MemoryStep";

let overview: MemoryOverview;
let model: MemoryModel;
let calls: { command: string; args: unknown }[];

/** Ce que ferait le cœur : la règle de résolution appliquée à chaque source. */
function resolve(next: MemoryOverview): MemoryOverview {
  const { settings } = next;
  return {
    ...next,
    general: settings.enabled || Object.values(settings.modules).includes("toujours"),
    sources: next.sources.map((source) => {
      const mode = settings.modules[source.id] ?? "herite";
      const noted = mode === "toujours" || (mode === "herite" && settings.enabled);
      return { ...source, mode, noted, active: noted && !settings.paused };
    }),
  };
}

beforeEach(() => {
  calls = [];
  overview = resolve({
    settings: { enabled: true, paused: false, folder: null, modules: {}, files: [], rawDays: 90, announced: false },
    general: true,
    folder: "/Users/alex/Documents/Alfred/Memoire",
    defaultFolder: "/Users/alex/Documents/Alfred/Memoire",
    folderExists: false,
    sources: [
      { id: "reunions", name: "Réunions", mode: "herite", noted: false, active: false },
      { id: "finances", name: "Finances", mode: "herite", noted: false, active: false },
      { id: "coffre", name: "Coffre", mode: "herite", noted: false, active: false, secret: true },
      { id: "agent", name: "Notes de l’agent", mode: "herite", noted: false, active: false },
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
      if (patch.announced !== undefined) settings.announced = patch.announced;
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

it("montre la mémoire activée partout, puis la limite aux modules cochés, ou la coupe", async () => {
  const user = userEvent.setup();
  const updates = () => calls.filter((call) => call.command === "memory.update").map((call) => call.args);
  renderWithSocle(<MemoryStep footer={null} />);
  const all = await screen.findByRole("radio", { name: /Activée partout/ });
  await waitFor(() => expect(all).toBeChecked());
  // L’étape le dit : le message d’activation ne passera pas après l’accueil.
  await waitFor(() => expect(updates()).toEqual([{ announced: true }]));

  await user.click(screen.getByRole("radio", { name: /Seulement certains modules/ }));
  await user.click(await screen.findByRole("checkbox", { name: "Réunions" }));
  await waitFor(() =>
    expect(updates().slice(1)).toEqual([
      { enabled: false, paused: false },
      { module: "reunions", mode: "toujours" },
    ]),
  );
  expect(screen.getByRole("radio", { name: /Seulement certains modules/ })).toBeChecked();
  // Un module secret n’est jamais noté : rien à cocher.
  expect(screen.queryByRole("checkbox", { name: "Coffre" })).toBeNull();

  await user.click(screen.getByRole("radio", { name: /Pas de mémoire/ }));
  await waitFor(() => expect(overview.general).toBe(false));
  await user.click(all);
  await waitFor(() => expect(overview.settings.enabled).toBe(true));
});

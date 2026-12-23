import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.mock("../settings/open", () => ({ openSettings: vi.fn() }));
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke, onNativeEvent } from "../../lib/native";
import type { ModuleSummary } from "../../lib/types";
import { forgetLastKnown } from "../../shell/lastKnown";
import { renderSections } from "../modules/settingsHarness";
import { openSettings } from "../settings/open";
import type { MemoryOverview, MemoryPatch } from "./api";
import { useModuleMemorySection } from "./moduleMemory";

/** « Envoyer dans la mémoire », dans la page d’un module : éteint au départ, et seulement si le module le déclare. */
const vocal = { id: "vocal", name: "Vocal", memory: { help: "Le texte de chaque transcription." } } as ModuleSummary;

let overview: MemoryOverview;

beforeEach(() => {
  forgetLastKnown();
  vi.mocked(openSettings).mockClear();
  overview = {
    settings: { enabled: false, paused: false, folder: null, modules: {}, files: [], rawDays: 90 },
    general: false,
    folder: "/m",
    defaultFolder: "/m",
    folderExists: false,
    sources: [{ id: "vocal", name: "Vocal", mode: "herite", noted: false, active: false }],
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
  };
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "memory.update") {
      const patch = args as MemoryPatch;
      overview = { ...overview, settings: { ...overview.settings, files: patch.files ? [String(patch.module)] : [] } };
    }
    return overview;
  });
});

const render = (module: ModuleSummary) =>
  renderSections(() => {
    const section = useModuleMemorySection(module);
    return section ? [section] : [];
  });

it("est éteint au départ, s’active, et dit que la mémoire est désactivée", async () => {
  const user = userEvent.setup();
  render(vocal);
  const toggle = await screen.findByRole("switch", { name: "Envoyer dans la mémoire" });
  expect(toggle).not.toBeChecked();
  expect(screen.getByText("Le texte de chaque transcription.")).toBeInTheDocument();
  expect(screen.queryByText("La mémoire n’est pas activée pour ce module")).toBeNull();

  await user.click(toggle);
  expect(invoke).toHaveBeenCalledWith("memory.update", { module: "vocal", files: true });
  await waitFor(() => expect(screen.getByRole("switch", { name: "Envoyer dans la mémoire" })).toBeChecked());
  expect(screen.getByText("La mémoire n’est pas activée pour ce module")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /Ouvrir les réglages de la mémoire/ }));
  expect(openSettings).toHaveBeenCalledWith("memoire");
});

it("ne montre rien, et ne lit rien, pour un module qui n’envoie pas de fichier", () => {
  render({ ...vocal, memory: undefined });
  expect(screen.queryByText("Mémoire")).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
});

it("reste éteint pour un module aux données secrètes", async () => {
  overview.settings.files = ["vocal"];
  overview.sources[0].secret = true;
  render(vocal);
  const toggle = await screen.findByRole("switch", { name: "Envoyer dans la mémoire" });
  expect(toggle).toBeDisabled();
  expect(toggle).not.toBeChecked();
  expect(screen.getByText(/Les données de ce module sont secrètes/)).toBeInTheDocument();
});

it("s’affiche tout de suite si la mémoire ne répond jamais, et dit une lecture en échec", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  const { unmount } = render(vocal);
  expect(screen.getByText("Mémoire")).toBeInTheDocument();
  unmount();
  vi.mocked(invoke).mockRejectedValue(new Error("Base illisible."));
  render(vocal);
  expect(await screen.findByText("Base illisible.")).toBeInTheDocument();
});

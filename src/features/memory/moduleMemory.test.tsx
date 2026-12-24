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
import { useModuleMemory } from "./moduleMemory";

/** La mémoire, sur la page d’un module : ce qu’Alfred retient, et ses fichiers si le module sait en envoyer. */
const vocal = { id: "vocal", name: "Vocal", memory: { help: "Le texte de chaque transcription." } } as ModuleSummary;

let overview: MemoryOverview;

beforeEach(() => {
  forgetLastKnown();
  vi.mocked(openSettings).mockClear();
  overview = {
    settings: { enabled: false, paused: false, folder: null, modules: {}, files: [], rawDays: 90, announced: true },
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

let shown: ReturnType<typeof useModuleMemory>;
const render = (module: ModuleSummary) =>
  renderSections(() => {
    shown = useModuleMemory(module);
    return [{ id: "memory", settings: shown.settings }];
  });
const files = () => screen.findByRole("switch", { name: "Alfred garde ses fichiers en mémoire" });

it("les fichiers : éteint au départ, s’active, et dit que la mémoire est désactivée", async () => {
  const user = userEvent.setup();
  render(vocal);
  expect(await files()).not.toBeChecked();
  expect(screen.getByText("Le texte de chaque transcription.")).toBeInTheDocument();
  expect(screen.queryByText("La mémoire n’est pas activée pour ce module")).toBeNull();

  await user.click(await files());
  expect(invoke).toHaveBeenCalledWith("memory.update", { module: "vocal", files: true });
  await waitFor(async () => expect(await files()).toBeChecked());
  expect(await screen.findByText("La mémoire n’est pas activée pour ce module")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /Ouvrir les réglages de la mémoire/ }));
  expect(openSettings).toHaveBeenCalledWith("memoire");
});

it("un module qui n’envoie pas de fichier ne propose que de retenir ce qui s’y passe", async () => {
  render({ ...vocal, memory: undefined });
  expect(await screen.findByRole("switch", { name: "Alfred retient ce qui s’y passe" })).toBeInTheDocument();
  expect(screen.queryByRole("switch", { name: "Alfred garde ses fichiers en mémoire" })).toBeNull();
});

it("reste éteint pour un module aux données secrètes", async () => {
  overview.settings.files = ["vocal"];
  overview.sources[0].secret = true;
  render(vocal);
  expect(await files()).toBeDisabled();
  expect(await files()).not.toBeChecked();
});

it("une mémoire qui ne répond jamais ne montre rien ; une lecture en échec se dit", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  const { unmount } = render(vocal);
  expect(shown).toEqual({ settings: [], error: undefined });
  unmount();
  vi.mocked(invoke).mockRejectedValue(new Error("Base illisible."));
  render(vocal);
  await waitFor(() => expect(shown.error).toBe("Base illisible."));
});

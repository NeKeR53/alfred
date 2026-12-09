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
import { pressRowAction, renderSections } from "./sections.test-helper";
import { useVisionSection, type VisionLevel, type VisionModels } from "./VisionSection";

const level = (id: string, label: string, extra: Partial<VisionLevel> = {}): VisionLevel => ({
  id,
  label,
  repo: `org/${id}`,
  sizeMb: 3180,
  bytes: 3_333_461_920,
  license: "Apache 2.0",
  nonCommercial: false,
  summary: "Résumé.",
  installed: false,
  revision: null,
  ...extra,
});

let models: VisionModels;

beforeEach(() => {
  models = {
    available: true,
    status: "missing",
    levels: [
      level("qwen3-vl-4b", "Qwen3-VL 4B"),
      level("qwen2.5-vl-3b", "Qwen2.5-VL 3B", { license: "Qwen Research (usage non commercial)", nonCommercial: true }),
    ],
    current: null,
    recommended: "qwen3-vl-4b",
    downloading: null,
    error: null,
    damaged: null,
  };
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const id = (args as { level?: string } | undefined)?.level;
    if (command === "vision.model") return models;
    if (command === "vision.download") {
      models = {
        ...models,
        status: "downloading",
        downloading: { level: id ?? "", received: 1024 ** 3, total: 3 * 1024 ** 3 },
      };
      return models;
    }
    if (command === "vision.use") return { ...models, current: id };
    if (command === "vision.remove") {
      models = {
        ...models,
        current: null,
        levels: models.levels.map((one) => (one.id === id ? { ...one, installed: false } : one)),
      };
      return models;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("conseille un modèle, dit sa licence et le télécharge à la demande", async () => {
  const user = userEvent.setup();
  renderSections(() => [useVisionSection()]);
  expect(await screen.findByText("Conseillé")).toBeInTheDocument();
  expect(screen.getByText("Non commercial")).toBeInTheDocument();
  expect(screen.getByText(/Licence Qwen Research \(usage non commercial\)\./)).toBeInTheDocument();
  await pressRowAction(user, "Compréhension des images · Qwen3-VL 4B", "Télécharger Qwen3-VL 4B");
  expect(invoke).toHaveBeenCalledWith("vision.download", { level: "qwen3-vl-4b" });
  await waitFor(() => expect(screen.getByText(/Téléchargement : 1 Go sur 3 Go\./)).toBeInTheDocument());
});

it("dit le modèle utilisé, avec sa version, et le supprime après confirmation", async () => {
  const user = userEvent.setup();
  models = {
    ...models,
    status: "ready",
    current: "qwen3-vl-4b",
    levels: models.levels.map((one) =>
      one.id === "qwen3-vl-4b" ? { ...one, installed: true, revision: "1cd86af" } : one,
    ),
  };
  renderSections(() => [useVisionSection()]);
  expect(await screen.findByText("Utilisé")).toBeInTheDocument();
  expect(screen.getByText(/Version 1cd86af\./)).toBeInTheDocument();
  await pressRowAction(user, "Compréhension des images · Qwen3-VL 4B", "Supprimer Qwen3-VL 4B");
  const dialog = await screen.findByRole("alertdialog", { name: "Supprimer Qwen3-VL 4B ?" });
  expect(invoke).not.toHaveBeenCalledWith("vision.remove", expect.anything());
  await user.click(within(dialog).getByRole("button", { name: "Supprimer" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("vision.remove", { level: "qwen3-vl-4b" }));
});

it("dit pourquoi le modèle installé ne se charge pas", async () => {
  const unsupported =
    "la version 1cd86af du modèle Qwen/Qwen3-VL-4B-Instruct-GGUF n’est pas prise en charge par cette version d’Alfred";
  models = {
    ...models,
    status: "damaged",
    current: "qwen3-vl-4b",
    damaged: { level: "qwen3-vl-4b", message: `Compréhension des images : ${unsupported}.` },
    levels: models.levels.map((one) => (one.id === "qwen3-vl-4b" ? { ...one, installed: true } : one)),
  };
  renderSections(() => [useVisionSection()]);
  expect(await screen.findByText(new RegExp(unsupported))).toBeInTheDocument();
});

it("renvoie vers un service distant là où le moteur local n’existe pas", async () => {
  models = { ...models, available: false };
  renderSections(() => [useVisionSection()]);
  expect(await screen.findByText(/choisissez un service distant dans les capacités d’IA/)).toBeInTheDocument();
});

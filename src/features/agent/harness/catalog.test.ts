import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../../lib/native", async (original) => ({
  ...(await original<typeof import("../../../lib/native")>()),
  invoke: vi.fn(),
}));

import { invoke } from "../../../lib/native";

const listed = (version: string) => [
  { id: "default", name: `Opus ${version}`, efforts: [], alias: true, resolved: `claude-opus-${version}` },
  { id: "opus", name: `Opus ${version}`, efforts: [], alias: true, resolved: `claude-opus-${version}` },
];

beforeEach(() => {
  vi.resetModules();
  vi.mocked(invoke).mockReset();
});

it("propose les alias avant la lecture, puis la liste du CLI", async () => {
  const { knownModels, listModels } = await import("./index");
  vi.mocked(invoke).mockResolvedValue(listed("5.5"));
  expect(knownModels("claude").map((model) => model.name)).toEqual([
    "Modèle par défaut du compte",
    "Fable",
    "Opus",
    "Sonnet",
    "Haiku",
  ]);
  await listModels("claude", "/espace");
  expect(knownModels("claude").map((model) => model.name)).toEqual([
    "Modèle par défaut du compte (Opus 5.5)",
    "Opus 5.5",
  ]);
  expect(knownModels("codex")).toEqual([]);
});

it("relit la liste quand le CLI lance une autre version que celle annoncée", async () => {
  const { knownModels, listModels, noteLaunched } = await import("./index");
  vi.mocked(invoke).mockResolvedValue(listed("5.5"));
  await listModels("claude", "/espace");
  noteLaunched({ provider: "claude", asked: "opus", model: "claude-opus-5.5" });
  await listModels("claude", "/espace");
  expect(invoke).toHaveBeenCalledTimes(1);
  vi.mocked(invoke).mockResolvedValue(listed("5.6"));
  noteLaunched({ provider: "claude", asked: "opus", model: "claude-opus-5.6" });
  await listModels("claude", "/espace");
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(knownModels("claude")[1].name).toBe("Opus 5.6");
});

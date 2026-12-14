/**
 * Agent d’un module lancé depuis Alfred : ce que le module impose passe devant le réglage de l’utilisateur pour ce
 * module, qui passe devant les choix par défaut. Une autorisation imposée plus large attend l’accord.
 */
import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn(), onNativeEvent: vi.fn() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: native.onNativeEvent,
}));

import { useShell } from "../../shell/store";
import {
  applyModuleAgent,
  moduleAgentDefaults,
  resolveModuleAgent,
  setImposedAgent,
  useModuleAgentConsents,
} from "./moduleAgent";
import { useModuleModels } from "./moduleModel";
import { useAgents } from "./store";

let stored: Record<string, unknown>;
let consented: string | null;

const snapshotWith = (agent?: object) =>
  useShell.setState({
    snapshot: { path: "/espace", modules: [{ id: "pptx", name: "Présentations", agent }], sections: [] } as never,
  });

beforeEach(() => {
  stored = {};
  consented = null;
  useModuleModels.setState({ values: {}, autonomies: {}, errors: {} });
  useModuleAgentConsents.setState({ consented: {} });
  useAgents.setState({
    defaults: { provider: "claude", autonomy: "strict", models: { claude: { model: "sonnet" } } },
  });
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "settings.getMany") return { [(args.keys as string[])[0] as string]: stored.value ?? null };
    if (command === "settings.set") {
      stored.value = args.value;
      return null;
    }
    if (command === "moduleAgent.status") return { consented };
    if (command === "moduleAgent.consent") {
      consented = "ask";
      return { consented };
    }
    if (command === "moduleAgent.set") return { consented: (args.agent as { autonomy?: string }).autonomy ?? null };
    return null;
  });
});

const base = { provider: "claude" as const, model: "sonnet" };

it("sans rien d’imposé ni de réglé : les choix par défaut des agents", () => {
  const got = resolveModuleAgent({
    imposed: undefined,
    choice: null,
    autonomy: null,
    base,
    defaultAutonomy: "strict",
    consented: null,
  });
  expect(got).toEqual({ ...base, autonomy: "strict", imposed: { model: false, autonomy: false } });
});

it("le réglage du module passe devant le défaut ; l’imposé passe devant le réglage", () => {
  const user = { provider: "codex" as const, model: "gpt-5" };
  expect(
    resolveModuleAgent({
      imposed: undefined,
      choice: user,
      autonomy: "ask",
      base,
      defaultAutonomy: "strict",
      consented: null,
    }),
  ).toMatchObject({ provider: "codex", model: "gpt-5", autonomy: "ask" });
  expect(
    resolveModuleAgent({
      imposed: { provider: "opencode", model: "ollama/qwen3", effort: "high", autonomy: "strict" },
      choice: user,
      autonomy: "ask",
      base,
      defaultAutonomy: "strict",
      consented: null,
    }),
  ).toEqual({
    provider: "opencode",
    model: "ollama/qwen3",
    effort: "high",
    autonomy: "strict",
    imposed: { model: true, autonomy: true },
  });
});

it("une autorisation imposée plus large attend l’accord, puis s’applique", () => {
  const options = {
    imposed: { autonomy: "ask" as const },
    choice: null,
    autonomy: null,
    base,
    defaultAutonomy: "strict" as const,
  };
  expect(resolveModuleAgent({ ...options, consented: null })).toMatchObject({ autonomy: "strict", awaiting: "ask" });
  expect(resolveModuleAgent({ ...options, consented: "ask" })).toMatchObject({
    autonomy: "ask",
    imposed: { autonomy: true },
  });
  // L’accord vaut pour une valeur : un autre élargissement redemande.
  expect(resolveModuleAgent({ ...options, imposed: { autonomy: "workspace" }, consented: "ask" })).toMatchObject({
    autonomy: "strict",
    awaiting: "workspace",
  });
});

it("moduleAgentDefaults lit le réglage du module et l’accord, puis applique l’imposé", async () => {
  stored.value = { provider: "codex", model: "gpt-5", autonomy: "ask" };
  snapshotWith({ autonomy: "workspace" });
  expect(await moduleAgentDefaults("pptx")).toMatchObject({ provider: "codex", model: "gpt-5", autonomy: "workspace" });
  snapshotWith({ autonomy: "ask" });
  useModuleAgentConsents.setState({ consented: {} });
  stored.value = { autonomy: "strict" };
  useModuleModels.setState({ values: {}, autonomies: {} });
  expect(await moduleAgentDefaults("pptx")).toMatchObject({ provider: "claude", autonomy: "strict", awaiting: "ask" });
  await useModuleAgentConsents.getState().consent("pptx");
  expect(await moduleAgentDefaults("pptx")).toMatchObject({ autonomy: "ask" });
});

it("l’autorisation se garde avec le modèle, dans la même préférence", async () => {
  await useModuleModels.getState().load("pptx");
  await useModuleModels.getState().save("pptx", { provider: "codex", model: "gpt-5" });
  await useModuleModels.getState().saveAutonomy("pptx", "auto");
  expect(stored.value).toEqual({ provider: "codex", model: "gpt-5", autonomy: "auto" });
  await useModuleModels.getState().save("pptx", null);
  expect(stored.value).toEqual({ autonomy: "auto" });
  await useModuleModels.getState().saveAutonomy("pptx", null);
  expect(stored.value).toBeNull();
});

it("le créateur impose l’agent : effet immédiat, retour si le cœur refuse", async () => {
  snapshotWith(undefined);
  await setImposedAgent("pptx", { autonomy: "ask", provider: "claude", model: "" });
  expect(useShell.getState().snapshot?.modules[0]?.agent).toEqual({ autonomy: "ask", provider: "claude" });
  expect(native.invoke).toHaveBeenCalledWith("moduleAgent.set", {
    module: "pptx",
    agent: { autonomy: "ask", provider: "claude" },
  });
  native.invoke.mockRejectedValueOnce(new Error("refusé"));
  await expect(setImposedAgent("pptx", {})).rejects.toThrow("refusé");
  expect(useShell.getState().snapshot?.modules[0]?.agent).toEqual({ autonomy: "ask", provider: "claude" });
});

it("choisir un module dans la saisie donne à la conversation l’agent de ce module", async () => {
  snapshotWith({ provider: "codex", model: "gpt-5", effort: "high", autonomy: "strict" });
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: true, follow: {} });
  const id = useAgents.getState().create({ provider: "claude", model: "sonnet", autonomy: "ask" }).id;
  useAgents.getState().update(id, { module: "pptx", sessionId: "ancienne" });
  await applyModuleAgent(id, "pptx");
  const conversation = useAgents.getState().loaded[id]!;
  expect(conversation).toMatchObject({ provider: "codex", model: "gpt-5", effort: "high", autonomy: "strict" });
  expect(conversation.sessionId).toBeUndefined();
  // Un module changé pendant la lecture garde son propre choix.
  useAgents.getState().update(id, { module: undefined, provider: "claude", model: "sonnet", autonomy: "ask" });
  await applyModuleAgent(id, "pptx");
  expect(useAgents.getState().loaded[id]).toMatchObject({ provider: "claude", autonomy: "ask" });
});

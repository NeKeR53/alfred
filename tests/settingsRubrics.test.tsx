/**
 * Réglages, toutes les vues (rubriques, onglets, page d’un module), dans l’application :
 * - ce que la recherche promet sans ouvrir une rubrique (`settings/search.ts`) y est vraiment, « Avancé » compris ;
 * - un cœur qui ne répond jamais laisse chaque vue s’afficher, et le menu répondre.
 */
import "./support/dom";
import { act, configure, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, beforeEach, expect, it, vi } from "vitest";
import { App } from "../src/App";
import { useHarnesses } from "../src/features/agent/harness/installed";
import { openModuleSettings, openSettings } from "../src/features/settings/open";
import { useStartProgress } from "../src/features/settings/startProgress";
import { settingsTabs } from "../src/features/settings/tabs";
import { useShell } from "../src/shell/store";
import type { BuiltInTab } from "../src/shell/types";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { compileRubrics } from "./support/settings";
import { findShellNavigation } from "./support/shell";

beforeAll(compileRubrics, 60_000);
configure({ asyncUtilTimeout: 5_000 });
vi.setConfig({ testTimeout: 120_000 });

beforeEach(() => {
  localStorage.setItem("alfred.agents.installed", JSON.stringify(["claude", "codex", "opencode"]));
  useHarnesses.setState({ probes: {} });
  useStartProgress.setState({ progress: undefined, finished: false, answered: [] });
  useShell.setState({ ...useShell.getInitialState(), profile: "creator" }, true);
});

const voiceConfig = {
  ...{ whisperLevel: null, whisperModel: "/m/ggml.bin", language: "fr", voice: "", rate: 165, ttsBackend: "qwen" },
  ...{ kokoroPython: null, kokoroModel: null, kokoroVoices: null, kokoroVoice: "ff_siwis", qwenReference: null },
  ...{ qwenReferenceText: "Bonsoir.", partialIntervalMs: 700, readReplies: true, readPillTyped: false },
  ...{ enabled: true, dictation: true, pauseSendMs: 0 },
};

/** Chaque vue du menu : une rubrique, ou l’un de ses onglets. */
const views = settingsTabs.flatMap((rubric): { rubric: BuiltInTab; tab?: string; address: string }[] =>
  rubric.tabs
    ? rubric.tabs.map((tab) => ({ rubric, tab: tab.id, address: `${rubric.id}:${tab.id}` }))
    : [{ rubric, address: rubric.id }],
);

async function openApp(backend: FakeBackend) {
  render(<App />);
  await findShellNavigation();
  return backend;
}

const settings = () => screen.getByRole("dialog", { name: "Réglages" });

it("chaque réglage que la recherche promet est dans sa rubrique", async () => {
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  // Le cœur décrit toutes les fonctions d’IA et la voix, comme sur un vrai poste.
  const providers = backend.handlers["ai.providers"]?.({}) as { providers: Array<Record<string, unknown>> };
  const known = new Set(providers.providers.map(({ capability }) => capability));
  for (const capability of ["decisions", "transcription", "diarization", "speech", "llm"])
    if (!known.has(capability)) providers.providers.push({ ...providers.providers[0], capability, label: capability });
  backend.handlers["ai.providers"] = () => providers;
  backend.handlers["voice.settings.get"] = () => voiceConfig;
  backend.handlers["voice.library.list"] = () => ({ voices: [], main: "alfred", kokoro: false });
  // La section des conversations archivées n’existe que s’il y en a.
  backend.conversations.set("ancienne", {
    ...{ id: "ancienne", title: "Ancienne", provider: "claude", cwd: "/espace", autonomy: "ask" },
    ...{ createdAt: 1, updatedAt: 1, archived: true, unread: false, started: true, turns: [] },
  });
  await openApp(backend);
  const user = userEvent.setup();
  const missing: string[] = [];
  for (const { rubric, tab, address } of views) {
    const promised = (rubric.searchEntries ?? []).filter((entry) => entry.tab === tab);
    act(() => openSettings(address));
    await screen.findByRole("heading", { level: 1, name: rubric.label });
    const absent = () =>
      promised.filter(
        ({ id }) => !settings().querySelector(`[data-setting="${CSS.escape(id)}"], [data-section="${CSS.escape(id)}"]`),
      );
    const deadline = performance.now() + 3_000;
    while (absent().length > 0 && performance.now() < deadline) {
      // « Avancé » replié ne monte pas ses réglages : la recherche le déplie, le test aussi.
      const advanced = within(settings()).queryByRole("button", { name: "Avancé" });
      if (advanced?.getAttribute("aria-expanded") === "false") await user.click(advanced);
      await act(() => new Promise<void>((resolve) => setTimeout(resolve, 50)));
    }
    missing.push(...absent().map(({ id, label }) => `${address} : ${id} (${label})`));
  }
  expect(missing).toEqual([]);
});

it("le cœur ne répond jamais : chaque vue s’affiche quand même, et le menu répond", async () => {
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  await openApp(backend);
  await screen.findByRole("treegrid", { name: "Agents" });
  backend.invoke = () => new Promise(() => undefined);
  const user = userEvent.setup();
  const failed = vi.spyOn(console, "error");
  act(() => openSettings("premiers"));
  const menu = within(await screen.findByRole("navigation", { name: "Rubriques des réglages" }));
  for (const { rubric, tab } of views) {
    await user.click(menu.getByRole("button", { name: new RegExp(`^${rubric.label}( |\\d|$)`) }));
    if (tab)
      await user.click(
        within(settings()).getByRole("tab", { name: rubric.tabs?.find((one) => one.id === tab)?.label ?? "" }),
      );
    expect(await screen.findByRole("heading", { level: 1, name: rubric.label })).toBeVisible();
    // Une vue vide serait une panne muette : elle montre ce qu’elle sait, ou qu’elle attend.
    expect(within(settings()).queryByRole("button", { name: "Réessayer" }), rubric.id).toBeNull();
  }
  act(() => openModuleSettings("suivi"));
  expect(await screen.findByRole("heading", { level: 1, name: "Suivi" })).toBeVisible();
  expect(failed.mock.calls.filter(([message]) => String(message).startsWith("Rubrique des Réglages"))).toEqual([]);
});

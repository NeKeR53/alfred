import { act, screen, waitFor, within } from "@testing-library/react";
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
import { forgetLastKnown } from "../../shell/lastKnown";
import { renderSections } from "../space/sections.test-helper";
import type { AiProviders, FeatureStatus, LearnedModel, LocalModels } from "./api";
import { useSensesSections } from "./SensesTab";

function feature(capability: string, extra: Partial<FeatureStatus> = {}): FeatureStatus {
  return {
    capability,
    label: capability,
    mode: "default",
    baseUrl: "",
    model: "",
    voice: "",
    defaultModel: "",
    hasKey: false,
    effective: "local",
    via: "default",
    complete: true,
    effectiveHost: null,
    effectiveModel: null,
    service: null,
    local: { available: true, ready: false },
    ...extra,
  };
}

function local(capability: string, extra: Partial<LocalModels> = {}): LocalModels {
  return {
    capability,
    available: true,
    options: [],
    current: null,
    wanted: null,
    downloading: null,
    error: null,
    damaged: null,
    serving: null,
    removable: false,
    ...extra,
  };
}

const GB = 1000 ** 3;

let providers: AiProviders;
let locals: LocalModels[];
let calls: { command: string; args: Record<string, unknown> }[];
let learned: LearnedModel;

beforeEach(() => {
  forgetLastKnown();
  calls = [];
  providers = {
    service: null,
    default: { mode: "local", effective: "local", baseUrl: "", host: null, hasKey: false },
    providers: [
      feature("embeddings", { local: { available: true, ready: true } }),
      feature("transcription"),
      feature("llm", { local: { available: false, ready: false }, complete: false, via: "none" }),
    ],
  };
  locals = [
    local("embeddings", {
      options: [{ id: "bge-m3", label: "BGE-M3", bytes: 2 * GB, installed: true, recommended: true, summary: "" }],
      current: "bge-m3",
    }),
    local("transcription", {
      removable: true,
      options: [
        { id: "base", label: "Whisper base", bytes: GB / 2, installed: true, recommended: false, summary: "" },
        { id: "small", label: "Whisper small", bytes: GB / 2, installed: true, recommended: false, summary: "" },
        { id: "turbo", label: "Whisper turbo", bytes: 2 * GB, installed: false, recommended: true, summary: "" },
      ],
      current: "small",
      wanted: "turbo",
    }),
  ];
  learned = {
    model: "laya-0.5",
    sizeMb: 858,
    status: "missing",
    received: null,
    total: null,
    error: null,
    damaged: null,
  };
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args: (args ?? {}) as Record<string, unknown> });
    switch (command) {
      case "ai.providers":
        return providers;
      case "ai.localModels":
        return { models: locals };
      case "models.source":
        return {
          endpoint: "https://huggingface.co",
          host: "huggingface.co",
          origin: "default",
          custom: null,
          hasToken: false,
          envEndpoint: false,
          envToken: false,
          loginToken: false,
          cacheDir: "/cache",
        };
      case "ai.setProvider":
        return feature(String((args as { capability: string }).capability));
      case "ai.downloadLocalModel":
      case "ai.useLocalModel":
      case "ai.removeLocalModel":
        return locals[1];
      case "learned.model":
        return learned;
      case "learned.download":
        learned = { ...learned, status: "downloading", received: 0, total: 858 * 1024 * 1024 };
        return learned;
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  });
});

const show = () => renderSections(useSensesSections, "Voir, entendre, chercher");
/** La ligne d’un travail, par son nom. */
const row = async (name: string) =>
  (await screen.findByText(name)).closest<HTMLElement>("[data-setting]") as HTMLElement;

it("s’affiche quand même si le cœur ne répond jamais", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  show();
  expect(await screen.findByRole("heading", { name: "Voir, entendre, chercher" })).toBeInTheDocument();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("dit, pour chaque travail, où il se fait et ce qui manque ; un travail sans modèle d’ici est toujours en ligne", async () => {
  const user = userEvent.setup();
  show();
  const search = await row("Chercher par le sens");
  expect(within(search).getByRole("radio", { name: "Ici" })).toBeChecked();
  expect(within(search).getByRole("button", { name: /BGE-M3/ })).toBeInTheDocument();
  const write = await row("Résumer et rédiger");
  expect(within(write).getByText("Toujours en ligne")).toBeInTheDocument();
  expect(within(write).getByRole("button", { name: "Ajouter une clé" })).toBeInTheDocument();
  const voice = await row("Transcrire votre voix");
  await user.click(within(voice).getByRole("button", { name: "Télécharger, 2 Go" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.downloadLocalModel")?.args).toEqual({
      capability: "transcription",
      model: "turbo",
    }),
  );
});

it("suit l’avancement d’un téléchargement par les annonces du cœur, sans relire ni minuterie", async () => {
  let announce: ((payload: unknown) => void) | undefined;
  vi.mocked(onNativeEvent).mockImplementation((event, handler) => {
    if (event === "ai:local") announce = handler;
    return () => {};
  });
  locals[1] = { ...locals[1], downloading: { model: "turbo", received: GB, total: 2 * GB } };
  show();
  expect(await screen.findByText("1 Go / 2 Go")).toBeInTheDocument();
  const reads = () => calls.filter((call) => call.command === "ai.localModels").length;
  const before = reads();
  act(() =>
    announce?.({ capability: "transcription", downloading: { model: "turbo", received: 1.5 * GB, total: 2 * GB } }),
  );
  expect(await screen.findByText("1,5 Go / 2 Go")).toBeInTheDocument();
  expect(reads()).toBe(before);
  // Fin : le cœur l’annonce sans avancement, tout se relit.
  locals[1] = { ...locals[1], downloading: null };
  act(() => announce?.({ capability: "transcription", downloading: null }));
  await waitFor(() => expect(reads()).toBe(before + 1));
});

it("« Choisir le bon agent » reste ici : il se télécharge, son avancement se suit, puis il se tait", async () => {
  let announce: (() => void) | undefined;
  vi.mocked(onNativeEvent).mockImplementation((event, handler) => {
    if (event === "learned:changed") announce = () => handler(null);
    return () => {};
  });
  const user = userEvent.setup();
  show();
  const line = await row("Choisir le bon agent");
  expect(within(line).getByText("Toujours ici")).toBeInTheDocument();
  await user.click(await within(line).findByRole("button", { name: "Télécharger, 900 Mo" }));
  await waitFor(() => expect(calls.some((call) => call.command === "learned.download")).toBe(true));
  learned = { ...learned, received: 429 * 1024 * 1024 };
  act(() => announce?.());
  expect(await within(line).findByText("450 Mo / 900 Mo")).toBeInTheDocument();
  learned = { ...learned, status: "ready", received: null, total: null };
  act(() => announce?.());
  await waitFor(() => expect(within(line).queryByText("450 Mo / 900 Mo")).toBeNull());
  expect(within(line).queryByRole("button", { name: /Télécharger/ })).toBeNull();
});

it("un état illisible se dit, jamais comme une absence ; les autres travaux restent", async () => {
  const answer = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "learned.model" || command === "ai.localModels") throw new Error("le cœur a refusé");
    return answer?.(command, args);
  });
  show();
  expect(await screen.findByText("L’état du modèle n’a pas pu être lu : le cœur a refusé")).toBeInTheDocument();
  expect(await screen.findByText("L’état des modèles locaux n’a pas pu être lu")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Réessayer" })).toBeInTheDocument();
  expect(await row("Chercher par le sens")).toBeInTheDocument();
});

it("montre la place prise, et libère un modèle qui ne sert pas ; annuler ne supprime rien", async () => {
  const user = userEvent.setup();
  show();
  expect(await screen.findByRole("heading", { name: "3 Go sur le disque" })).toBeInTheDocument();
  expect(screen.getAllByText(/Transcrire votre voix · Whisper base/).length).toBeGreaterThan(0);
  await user.click(screen.getByRole("button", { name: "Libérer…" }));
  let dialog = await screen.findByRole("dialog", { name: "Libérer de la place" });
  // Pas le modèle qui sert : seulement Whisper base.
  expect(within(dialog).getAllByRole("checkbox")).toHaveLength(1);
  await user.click(within(dialog).getByRole("button", { name: "Annuler" }));
  expect(calls.some((call) => call.command === "ai.removeLocalModel")).toBe(false);
  await user.click(screen.getByRole("button", { name: "Libérer…" }));
  dialog = await screen.findByRole("dialog", { name: "Libérer de la place" });
  await user.click(within(dialog).getByRole("checkbox", { name: /Whisper base · 500 Mo/ }));
  await user.click(within(dialog).getByRole("button", { name: "Supprimer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.removeLocalModel")?.args).toEqual({
      capability: "transcription",
      model: "base",
    }),
  );
});

it("libère l’ancien modèle de la recherche par le sens, sans le proposer comme choix", async () => {
  const user = userEvent.setup();
  locals = [
    local("embeddings", {
      options: [
        { id: "org/gemma", label: "EmbeddingGemma", bytes: GB, installed: true, recommended: true, summary: "" },
      ],
      current: "org/gemma",
      former: [{ id: "BAAI/bge-m3", label: "bge-m3", bytes: 2 * GB, installed: true, recommended: false, summary: "" }],
    }),
  ];
  show();
  await user.click(await screen.findByRole("button", { name: "Libérer…" }));
  const dialog = await screen.findByRole("dialog", { name: "Libérer de la place" });
  await user.click(within(dialog).getByRole("checkbox", { name: /bge-m3 · 2 Go/ }));
  await user.click(within(dialog).getByRole("button", { name: "Supprimer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.removeLocalModel")?.args).toEqual({
      capability: "embeddings",
      model: "BAAI/bge-m3",
    }),
  );
});

it("une réponse d’un cœur d’avant, « ici » mais incomplète, reste ici : jamais une clé demandée", async () => {
  providers.default = { mode: "auto", effective: "local", baseUrl: "", host: null, hasKey: false };
  providers.providers = providers.providers.map((entry) =>
    entry.capability === "llm" ? entry : { ...entry, via: "service", complete: false },
  );
  show();
  for (const name of ["Chercher par le sens", "Transcrire votre voix"]) {
    const line = await row(name);
    expect(within(line).getByRole("radio", { name: "Ici" })).toBeChecked();
    expect(within(line).queryByRole("button", { name: "Ajouter une clé" })).toBeNull();
  }
  expect(calls.some((call) => call.command === "ai.setProvider")).toBe(false);
});

it("renoncer à choisir le modèle en ligne laisse le travail ici", async () => {
  providers.default = {
    mode: "auto",
    effective: "local",
    baseUrl: "https://api.openai.com/v1",
    host: "api.openai.com",
    hasKey: true,
  };
  const answer = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === "ai.listModels"
      ? { ok: true, models: ["text-embedding-3-small", "text-embedding-3-large"], filtered: true }
      : answer?.(command, args),
  );
  const user = userEvent.setup();
  show();
  const line = await row("Chercher par le sens");
  await user.click(within(line).getByRole("radio", { name: "En ligne" }));
  const dialog = await screen.findByRole("dialog", { name: /modèle chez/ });
  await user.click(within(dialog).getByRole("button", { name: "Annuler" }));
  await waitFor(() => expect(within(line).getByRole("radio", { name: "Ici" })).toBeChecked());
  expect(calls.some((call) => call.command === "ai.setProvider")).toBe(false);
});

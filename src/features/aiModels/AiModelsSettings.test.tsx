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
import type { AiSetupStep } from "../setup/api";
import { pressRowAction, renderSections } from "../space/sections.test-helper";
import { useAiModelsRubric, useAiModelsSections } from "./AiModelsSettings";
import type { AiProviders, FeatureStatus, LearnedModel, LocalModels, ModuleProviders } from "./api";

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

const GB = 1024 * 1024 * 1024;

let providers: AiProviders;
let locals: LocalModels[];
let modules: ModuleProviders["modules"];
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
  modules = [];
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
      case "ai.moduleProviders":
        return { modules };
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
      case "ai.listModels":
        return { ok: true, models: ["gpt-4o-mini", "gpt-4.1"], filtered: true };
      case "ai.testProvider":
        return { ok: true, message: "api.openai.com répond." };
      case "ai.setProvider":
        return feature(String((args as { capability: string }).capability));
      case "ai.downloadLocalModel":
      case "ai.useLocalModel":
      case "ai.removeLocalModel":
        return locals[1];
      case "ai.setModuleProvider":
        return { steps: [] };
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

it("s’affiche quand même si le cœur ne répond jamais", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  renderSections(useAiModelsSections, "Modèles d’IA");
  for (const title of ["Par défaut", "Par fonctionnalité", "Par module", "Place sur l’ordinateur"])
    expect(await screen.findByRole("heading", { name: title })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: /Pour toutes les fonctionnalités/ })).toBeInTheDocument();
});

it("montre une ligne par fonctionnalité, un seul modèle chacune, et le téléchargement s’il manque", async () => {
  const user = userEvent.setup();
  renderSections(useAiModelsSections, "Modèles d’IA");
  expect(await screen.findByText("Suit le réglage par défaut · Local · BGE-M3")).toBeInTheDocument();
  expect(screen.getByText("Suit le réglage par défaut · Local · Whisper turbo")).toBeInTheDocument();
  expect(screen.getByText("Aucun modèle sur cet ordinateur : choisissez une API.")).toBeInTheDocument();
  // Aucune liste de modèles dans la page : Whisper small, téléchargé, n’a pas de ligne à lui.
  expect(screen.queryByText(/Whisper (small|base)/)).not.toBeInTheDocument();
  await pressRowAction(user, "Transcription de la parole", "Télécharger (2 Go)");
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.downloadLocalModel")?.args).toEqual({
      capability: "transcription",
      model: "turbo",
    }),
  );
  // Une ligne pour l’espace pris, avec de quoi libérer le modèle qui ne sert pas.
  expect(screen.getByText("3 Go de modèles sur cet ordinateur, dont 1 qui ne sert pas.")).toBeInTheDocument();
});

it("suit l’avancement d’un téléchargement par les annonces du cœur, sans relire ni minuterie", async () => {
  let announce: ((payload: unknown) => void) | undefined;
  vi.mocked(onNativeEvent).mockImplementation((event, handler) => {
    if (event === "ai:local") announce = handler;
    return () => {};
  });
  locals[1] = { ...locals[1], downloading: { model: "turbo", received: GB, total: 2 * GB } };
  renderSections(useAiModelsSections, "Modèles d’IA");
  expect(await screen.findByText(/Whisper turbo · Téléchargement : 1 Go sur 2 Go\./)).toBeInTheDocument();
  expect(screen.getByText("Téléchargement")).toBeInTheDocument();
  const reads = () => calls.filter((call) => call.command === "ai.localModels").length;
  const before = reads();
  act(() =>
    announce?.({ capability: "transcription", downloading: { model: "turbo", received: 1.5 * GB, total: 2 * GB } }),
  );
  expect(await screen.findByText(/Téléchargement : 1,5 Go sur 2 Go\./)).toBeInTheDocument();
  expect(reads()).toBe(before);
  // Fin : le cœur l’annonce sans avancement, tout se relit.
  locals[1] = { ...locals[1], downloading: null, current: "turbo", wanted: null };
  locals[1].options = locals[1].options.map((option) =>
    option.id === "turbo" ? { ...option, installed: true } : option,
  );
  act(() => announce?.({ capability: "transcription", downloading: null }));
  await waitFor(() => expect(reads()).toBe(before + 1));
  expect(await screen.findByText("Suit le réglage par défaut · Local · Whisper turbo")).toBeInTheDocument();
});

it("les décisions apprises (Laya 0.5) ont leur ligne sous « Décisions » : état, téléchargement, avancement", async () => {
  let announce: (() => void) | undefined;
  vi.mocked(onNativeEvent).mockImplementation((event, handler) => {
    if (event === "learned:changed") announce = () => handler(null);
    return () => {};
  });
  providers.providers.splice(1, 0, feature("decisions"));
  const user = userEvent.setup();
  renderSections(useAiModelsSections, "Modèles d’IA");
  const description = "Apprend de vos choix à quel agent va une demande. Sur cet ordinateur · 858 Mo";
  expect(await screen.findByText(description)).toBeInTheDocument();
  const labels = screen.getAllByText(/^(Décisions|Décisions apprises · Laya 0\.5|Transcription de la parole)$/);
  expect(labels.map((label) => label.textContent)).toEqual([
    "Décisions",
    "Décisions apprises · Laya 0.5",
    "Transcription de la parole",
  ]);
  await pressRowAction(user, "Décisions apprises · Laya 0.5", "Télécharger (858 Mo)");
  await waitFor(() => expect(calls.some((call) => call.command === "learned.download")).toBe(true));
  learned = { ...learned, received: 429 * 1024 * 1024 };
  act(() => announce?.());
  expect(await screen.findByText(`${description} · Téléchargement : 429 Mo sur 858 Mo.`)).toBeInTheDocument();
  learned = { ...learned, status: "ready", received: null, total: null };
  act(() => announce?.());
  expect(await screen.findByText(description)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Télécharger \(858 Mo\)/ })).not.toBeInTheDocument();
});

it("l’état des décisions apprises illisible se dit dans leur ligne, jamais comme une absence", async () => {
  const answer = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "learned.model") throw new Error("le cœur a refusé");
    return answer?.(command, args);
  });
  providers.providers.splice(1, 0, feature("decisions"));
  renderSections(useAiModelsSections, "Modèles d’IA");
  expect(await screen.findByText("L’état du modèle n’a pas pu être lu : le cœur a refusé")).toBeInTheDocument();
});

it("passe une fonctionnalité de Local à une API : fournisseur et clé, liste des modèles, essai, puis rangement", async () => {
  const user = userEvent.setup();
  renderSections(useAiModelsSections, "Modèles d’IA");
  await screen.findByText("Suit le réglage par défaut · Local · BGE-M3");
  await pressRowAction(user, "Modèle de langage", "Configurer…");
  let dialog = await screen.findByRole("dialog");
  // Pas de modèle de langage sur cet ordinateur : le choix n’est pas proposé.
  expect(within(dialog).queryByRole("radio", { name: /Sur cet ordinateur/ })).not.toBeInTheDocument();
  await user.click(within(dialog).getByRole("radio", { name: /Par une API/ }));
  await user.click(within(dialog).getByRole("button", { name: "Continuer" }));
  dialog = await screen.findByRole("dialog", { name: /: API$/ });
  // Pas de champ de modèle avant la liste : il vient après l’adresse et la clé.
  expect(within(dialog).queryByRole("combobox", { name: /Modèle/ })).not.toBeInTheDocument();
  await user.type(within(dialog).getByLabelText(/Clé API/), "sk-test");
  await user.click(within(dialog).getByRole("button", { name: "Continuer" }));
  dialog = await screen.findByRole("dialog", { name: /: modèle$/ });
  await user.type(within(dialog).getByRole("combobox", { name: /Modèle/ }), "gpt-4o");
  await user.click(await screen.findByRole("option", { name: "gpt-4o-mini" }));
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(calls.some((call) => call.command === "ai.setProvider")).toBe(true));
  const commands = calls.map((call) => call.command);
  expect(commands.indexOf("ai.listModels")).toBeLessThan(commands.indexOf("ai.testProvider"));
  expect(commands.indexOf("ai.testProvider")).toBeLessThan(commands.indexOf("ai.setProvider"));
  expect(calls.find((call) => call.command === "ai.listModels")?.args).toMatchObject({
    capability: "llm",
    baseUrl: "https://api.openai.com/v1",
    key: "sk-test",
  });
  expect(calls.find((call) => call.command === "ai.setProvider")?.args).toMatchObject({
    capability: "llm",
    mode: "remote",
    remote: { baseUrl: "https://api.openai.com/v1", model: "gpt-4o-mini" },
    key: "sk-test",
  });
});

it("garde la modale ouverte quand l’API refuse la clé", async () => {
  const user = userEvent.setup();
  const base = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === "ai.listModels"
      ? { ok: false, reason: "failed", models: [], message: "api.openai.com refuse l’accès (401 Unauthorized)." }
      : base?.(command, args),
  );
  renderSections(useAiModelsSections, "Modèles d’IA");
  await screen.findByText("Suit le réglage par défaut · Local · BGE-M3");
  await pressRowAction(user, "Modèle de langage", "Configurer…");
  const dialog = await screen.findByRole("dialog");
  await user.click(within(dialog).getByRole("radio", { name: /Par une API/ }));
  await user.click(within(dialog).getByRole("button", { name: "Continuer" }));
  const api = await screen.findByRole("dialog", { name: /: API$/ });
  await user.click(within(api).getByRole("button", { name: "Continuer" }));
  expect(await within(api).findByText(/refuse l’accès \(401/)).toBeInTheDocument();
  expect(calls.some((call) => call.command === "ai.setProvider")).toBe(false);
});

it("un module recommande son modèle ; on le voit, avec la raison, et on peut le remplacer", async () => {
  const user = userEvent.setup();
  const step: AiSetupStep = {
    key: "reunions/ai:transcription",
    module: "reunions",
    capability: "transcription",
    label: "Transcription des réunions",
    help: "",
    optional: false,
    state: "ready",
    via: "recommended",
    provider: "remote",
    model: "whisper-large-v3",
    host: "api.groq.com",
    service: null,
    localReady: false,
    localInstallable: false,
    publisher: null,
    recommended: { mode: "remote", host: "api.groq.com", model: "whisper-large-v3", usable: true },
    general: { provider: "local", host: null, model: null },
    choice: { mode: "auto", baseUrl: "", model: "", hasKey: false },
  };
  modules = [{ module: "reunions", name: "Réunions", steps: [step], warnings: [] }];
  renderSections(useAiModelsSections, "Modèles d’IA");
  expect(await screen.findByText("whisper-large-v3 chez api.groq.com · recommandé par le module.")).toBeInTheDocument();
  await pressRowAction(user, "Réunions · Transcription des réunions", "Configurer…");
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByRole("radio", { name: /Comme proposé par le module/ })).toBeChecked();
  expect(within(dialog).getByText(/vos données y sont envoyées/)).toBeInTheDocument();
  await user.click(within(dialog).getByRole("radio", { name: /Comme le réglage général/ }));
  await user.click(within(dialog).getByRole("button", { name: "Continuer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.setModuleProvider")?.args).toEqual({
      module: "reunions",
      capability: "transcription",
      mode: "capability",
    }),
  );
});

it("règle une API par défaut une fois, sans modèle : chaque fonctionnalité y choisira le sien", async () => {
  const user = userEvent.setup();
  renderSections(useAiModelsSections, "Modèles d’IA");
  await screen.findByText(/Sur cet ordinateur : les modèles se téléchargent une fois/);
  await pressRowAction(user, "Réglage par défaut", "Configurer…");
  const dialog = await screen.findByRole("dialog");
  await user.click(within(dialog).getByRole("radio", { name: /Par une API/ }));
  await user.click(within(dialog).getByRole("button", { name: "Continuer" }));
  const api = await screen.findByRole("dialog", { name: /: API$/ });
  await user.type(within(api).getByLabelText(/Clé API/), "sk-defaut");
  await user.click(within(api).getByRole("button", { name: "Continuer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.setProvider")?.args).toEqual({
      capability: "default",
      mode: "remote",
      remote: { baseUrl: "https://api.openai.com/v1", model: "" },
      key: "sk-defaut",
    }),
  );
});

async function chooseLocal(user: ReturnType<typeof userEvent.setup>, row: string, model: RegExp) {
  await pressRowAction(user, row, "Configurer…");
  const mode = await screen.findByRole("dialog");
  await user.click(within(mode).getByRole("radio", { name: /Sur cet ordinateur/ }));
  await user.click(within(mode).getByRole("button", { name: "Continuer" }));
  const dialog = await screen.findByRole("dialog", { name: /modèle sur cet ordinateur$/ });
  await user.click(within(dialog).getByRole("button", { name: /Modèle/ }));
  await user.click(await screen.findByRole("option", { name: model }));
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
}

it("un seul choix de modèle local : chaque option dit sa taille et son état ; un modèle déjà là sert tout de suite", async () => {
  const user = userEvent.setup();
  renderSections(useAiModelsSections, "Modèles d’IA");
  await screen.findByText("Suit le réglage par défaut · Local · Whisper turbo");
  await pressRowAction(user, "Transcription de la parole", "Configurer…");
  const mode = await screen.findByRole("dialog");
  await user.click(within(mode).getByRole("radio", { name: /Sur cet ordinateur/ }));
  await user.click(within(mode).getByRole("button", { name: "Continuer" }));
  const dialog = await screen.findByRole("dialog", { name: /modèle sur cet ordinateur$/ });
  await user.click(within(dialog).getByRole("button", { name: /Modèle/ }));
  expect(await screen.findByRole("option", { name: "Whisper turbo · 2 Go · à télécharger · conseillé" })).toBeVisible();
  await user.click(screen.getByRole("option", { name: "Whisper small · 512 Mo · téléchargé" }));
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.useLocalModel")?.args).toEqual({
      capability: "transcription",
      model: "small",
    }),
  );
  expect(calls.find((call) => call.command === "ai.setProvider")?.args).toEqual({
    capability: "transcription",
    mode: "local",
  });
  expect(calls.some((call) => call.command === "ai.downloadLocalModel")).toBe(false);
});

it("un modèle absent choisi se télécharge à l’enregistrement", async () => {
  const user = userEvent.setup();
  locals[1] = { ...locals[1], wanted: null };
  renderSections(useAiModelsSections, "Modèles d’IA");
  await screen.findByText("Suit le réglage par défaut · Local · Whisper small");
  await chooseLocal(user, "Transcription de la parole", /^Whisper turbo/);
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.downloadLocalModel")?.args).toEqual({
      capability: "transcription",
      model: "turbo",
    }),
  );
  const commands = calls.map((call) => call.command);
  expect(commands.indexOf("ai.useLocalModel")).toBeLessThan(commands.indexOf("ai.downloadLocalModel"));
});

it("la dictée peut servir un fichier de cet ordinateur", async () => {
  const user = userEvent.setup();
  renderSections(useAiModelsSections, "Modèles d’IA");
  await screen.findByText("Suit le réglage par défaut · Local · Whisper turbo");
  await chooseLocal(user, "Transcription de la parole", /Un fichier de cet ordinateur/);
  const file = await screen.findByRole("dialog", { name: "Modèle de dictée : un fichier" });
  await user.type(within(file).getByRole("textbox", { name: /Chemin du fichier/ }), "/autre/ggml-medium.bin");
  await user.click(within(file).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.useLocalModel")?.args).toEqual({
      capability: "transcription",
      model: "file",
      path: "/autre/ggml-medium.bin",
    }),
  );
  expect(calls.some((call) => call.command === "ai.downloadLocalModel")).toBe(false);
});

it("une erreur de téléchargement est lisible et se réessaie", async () => {
  const user = userEvent.setup();
  locals[1] = { ...locals[1], error: { model: "turbo", message: "127.0.0.1:9 est injoignable." } };
  renderSections(useAiModelsSections, "Modèles d’IA");
  expect(
    await screen.findByText(
      "Suit le réglage par défaut · Local · Whisper turbo · Le téléchargement a échoué : 127.0.0.1:9 est injoignable.",
    ),
  ).toBeInTheDocument();
  await pressRowAction(user, "Transcription de la parole", "Réessayer (2 Go)");
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.downloadLocalModel")?.args).toEqual({
      capability: "transcription",
      model: "turbo",
    }),
  );
});

it("libère un modèle qui ne sert pas, après confirmation ; annuler ne supprime rien", async () => {
  const user = userEvent.setup();
  renderSections(useAiModelsSections, "Modèles d’IA");
  await screen.findByText("3 Go de modèles sur cet ordinateur, dont 1 qui ne sert pas.");
  await pressRowAction(user, "Espace utilisé", "Libérer…");
  let dialog = await screen.findByRole("dialog", { name: "Libérer de la place" });
  // Ni le modèle qui sert, ni celui qu’on attend : seulement Whisper base.
  expect(within(dialog).getAllByRole("checkbox")).toHaveLength(1);
  await user.click(within(dialog).getByRole("button", { name: "Annuler" }));
  expect(calls.some((call) => call.command === "ai.removeLocalModel")).toBe(false);
  await pressRowAction(user, "Espace utilisé", "Libérer…");
  dialog = await screen.findByRole("dialog", { name: "Libérer de la place" });
  await user.click(within(dialog).getByRole("checkbox", { name: /Whisper base · 512 Mo/ }));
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
  renderSections(useAiModelsSections, "Modèles d’IA");
  await screen.findByText("3 Go de modèles sur cet ordinateur, dont 1 qui ne sert pas.");
  await pressRowAction(user, "Espace utilisé", "Libérer…");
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

it("la voix d’Alfred se télécharge depuis sa ligne ; en attendant, la voix du système parle", async () => {
  const user = userEvent.setup();
  providers.providers.push(feature("speech"));
  locals.push(
    local("speech", {
      options: [
        { id: "qwen", label: "Voix d’Alfred (Qwen)", bytes: 2 * GB, installed: false, recommended: true, summary: "" },
        { id: "system", label: "Voix du système", bytes: 0, installed: true, recommended: false, summary: "" },
      ],
      current: "system",
      wanted: "qwen",
    }),
  );
  renderSections(useAiModelsSections, "Modèles d’IA");
  expect(await screen.findByText("Suit le réglage par défaut · Local · Voix d’Alfred (Qwen)")).toBeInTheDocument();
  await pressRowAction(user, "Voix d’Alfred", "Télécharger (2 Go)");
  await waitFor(() =>
    expect(calls.find((call) => call.command === "ai.downloadLocalModel")?.args).toEqual({
      capability: "speech",
      model: "qwen",
    }),
  );
});

it("une fonctionnalité qui suit le réglage par défaut jamais touché tourne sur cet ordinateur : jamais « À configurer »", async () => {
  // Réponse d’un cœur d’avant le correctif : défaut `auto` montré « sur cet ordinateur », fonctionnalité incomplète.
  providers.default = { mode: "auto", effective: "local", baseUrl: "", host: null, hasKey: false };
  providers.providers = providers.providers.map((entry) =>
    entry.capability === "llm" ? entry : { ...entry, via: "service", complete: false },
  );
  renderSections(useAiModelsSections, "Modèles d’IA");
  expect(await screen.findByText("Suit le réglage par défaut · Local · BGE-M3")).toBeInTheDocument();
  expect(screen.getByText("Suit le réglage par défaut · Local · Whisper turbo")).toBeInTheDocument();
  expect(screen.queryByText(/L’API n’est pas complète/)).not.toBeInTheDocument();
  // Le modèle de la recherche est là : prêt. Celui de la dictée manque : à télécharger, avec sa taille.
  expect(screen.getAllByText("Prêt")).toHaveLength(1);
  expect(screen.getAllByText("À télécharger")).toHaveLength(1);
  expect(screen.getByRole("group", { name: "Actions sur Transcription de la parole" })).toBeInTheDocument();
  // Seul le modèle de langage, sans modèle local, reste à configurer.
  expect(screen.getAllByText("À configurer")).toHaveLength(1);
  expect(screen.getByText("Aucun modèle sur cet ordinateur : choisissez une API.")).toBeInTheDocument();
});

it("un module sans choix à lui suit le réglage général et le nomme : Parakeet Ultra, jamais un Whisper", async () => {
  const user = userEvent.setup();
  const step: AiSetupStep = {
    key: "reunions/ai:transcription",
    module: "reunions",
    capability: "transcription",
    label: "Transcription",
    help: "",
    optional: false,
    state: "ready",
    via: "capability",
    provider: "local",
    model: "Parakeet Ultra",
    host: null,
    service: null,
    localReady: true,
    localInstallable: false,
    publisher: null,
    recommended: null,
    general: { provider: "local", host: null, model: "Parakeet Ultra" },
    choice: { mode: "auto", baseUrl: "", model: "", hasKey: false },
  };
  modules = [{ module: "reunions", name: "Réunions", steps: [step], warnings: [] }];
  renderSections(useAiModelsSections, "Modèles d’IA");
  expect(await screen.findByText("Parakeet Ultra, sur cet ordinateur · réglage général.")).toBeInTheDocument();
  await pressRowAction(user, "Réunions · Transcription", "Configurer…");
  const dialog = await screen.findByRole("dialog");
  const general = within(dialog).getByRole("radio", { name: /Comme le réglage général \(Parakeet Ultra\)/ });
  expect(general).toBeChecked();
  expect(within(dialog).getByText("Aujourd’hui : Parakeet Ultra, sur cet ordinateur.")).toBeInTheDocument();
  expect(within(dialog).queryByText(/Whisper|par défaut/)).not.toBeInTheDocument();
});

it("montre où tourne l’IA, ce qu’elle fait et la place prise ; le détail par module est sous « Avancé »", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  renderSections(useAiModelsSections, "Modèles d’IA", { fold: true });
  for (const title of ["Par défaut", "Par fonctionnalité", "Place sur l’ordinateur"])
    expect(await screen.findByRole("heading", { name: title })).toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "Par module" })).toBeNull();
  // Les modèles secrets sont dans « Accès et confidentialité », la source dans « Source des modèles ».
  expect(screen.queryByRole("heading", { name: "Modèles secrets" })).toBeNull();
  expect(screen.queryByText("Source des modèles")).toBeNull();
  await user.click(screen.getByRole("button", { name: "Avancé" }));
  expect(await screen.findByRole("heading", { name: "Par module" })).toBeInTheDocument();
});

it("dit dans son état combien de fonctionnalités sont prêtes", async () => {
  renderSections(useAiModelsRubric, "Modèles d’IA");
  expect(await screen.findByText(/^\d+ fonctions? prêtes? sur \d+$/)).toBeInTheDocument();
});

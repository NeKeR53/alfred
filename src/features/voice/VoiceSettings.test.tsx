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
  HTMLElement.prototype.showPopover ??= () => {};
  HTMLElement.prototype.hidePopover ??= () => {};
});

import { invoke, onNativeEvent } from "../../lib/native";
import { pressRowAction, renderSections } from "../space/sections.test-helper";
import { useVoice } from "./store";
import { useVoiceSections } from "./VoiceSettings";

const render = (_node?: unknown) => renderSections(useVoiceSections, "Voix");

const config = {
  whisperLevel: null as string | null,
  whisperModel: "/m/ggml.bin",
  language: "fr",
  voice: "",
  rate: 165,
  ttsBackend: "qwen",
  kokoroPython: null,
  kokoroModel: null,
  kokoroVoices: null,
  kokoroVoice: "ff_siwis",
  qwenReference: null,
  qwenReferenceText: "Bonsoir.",
  partialIntervalMs: 700,
  readReplies: true,
  enabled: true,
};
let installed: boolean;
const GB = 1024 * 1024 * 1024;
const level = (id: string, bytes: number, summary: string) => ({
  id,
  label: `Whisper ${id}`,
  repo: "ggerganov/whisper.cpp",
  file: `ggml-${id}.bin`,
  bytes,
  summary,
  installed: false,
  revision: null as string | null,
});
let levels: {
  levels: ReturnType<typeof level>[];
  current: string | null;
  custom: string | null;
  downloading: { level: string; received: number; total: number } | null;
  error: { level: string; message: string } | null;
};
const levelsState = () => ({
  recommended: "large-v3-turbo",
  recommendedReason: "Conseillé avec 32 Go de mémoire.",
  ...levels,
});
const saved: unknown[] = [];
/** La ligne de réglage qui porte ce titre. */
/** La ligne de réglage d’un libellé : le premier ancêtre qui porte aussi ses actions. */
const row = (title: string) => {
  let element: HTMLElement | null = screen.getByText(title);
  while (element && !within(element).queryByRole("group", { name: `Actions sur ${title}` }))
    element = element.parentElement;
  return element as HTMLElement;
};
const status = () => ({
  configured: true,
  listenError: null,
  speakError: installed ? null : "Réglages vocaux invalides : la voix d'Alfred n'est pas installée.",
  listening: false,
  readReplies: true,
  enabled: true,
  qwenInstalled: installed,
});

beforeEach(() => {
  installed = false;
  saved.length = 0;
  config.whisperLevel = null;
  levels = {
    levels: [
      level("tiny", 77_691_713, "Le plus rapide, mais beaucoup de fautes : pour essayer."),
      level("small", 487_601_967, "Rapide et correct en français : pour un ordinateur modeste."),
      level("large-v3-turbo", 1.51 * GB, "Presque aussi précis que large-v3, plusieurs fois plus rapide."),
    ],
    current: null,
    custom: "/m/ggml.bin",
    downloading: null,
    error: null,
  };
  levels.levels[1] = { ...levels.levels[1], installed: true, revision: "5359861" };
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    if (command === "voice.whisper.levels") return levelsState();
    if (command === "voice.whisper.use") {
      levels.current = (args as { level: string }).level;
      config.whisperLevel = levels.current;
      return levelsState();
    }
    if (command === "voice.whisper.remove") {
      const id = (args as { level: string }).level;
      levels.levels = levels.levels.map((entry) =>
        entry.id === id ? { ...entry, installed: false, revision: null } : entry,
      );
      return levelsState();
    }
    if (command === "voice.whisper.download") {
      const id = (args as { level: string }).level;
      levels.downloading = { level: id, received: 300 * 1024 * 1024, total: 1.51 * GB };
      return levelsState();
    }
    if (command === "voice.settings.set") {
      saved.push((args as { config: unknown }).config);
      return status();
    }
    if (command === "voice.settings.get") return config;
    if (command === "voice.status") return status();
    if (command === "voice.voices") return [];
    if (command === "voice.qwen.install") {
      // En arrière-plan : l’avancement d’abord, la voix à la relecture suivante.
      const running = { ...status(), qwenDownload: { received: 0, total: 2 * GB } };
      installed = true;
      return running;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("la voix d’Alfred s’installe depuis les Réglages ; en attendant, la voix du système parle", async () => {
  const user = userEvent.setup();
  let changed: (() => void) | undefined;
  vi.mocked(onNativeEvent).mockImplementation((event, handler) => {
    if (event === "voice:qwen") changed = () => handler(null);
    return () => undefined;
  });
  render();
  expect(
    await screen.findByText("La voix d’Alfred n’est pas installée : en attendant, la voix du système parle."),
  ).toBeVisible();
  expect(screen.getByRole("button", { name: /Synthèse/ })).toHaveTextContent("Alfred");
  await user.click(screen.getByRole("button", { name: "Télécharger" }));
  expect(await screen.findByText(/^Téléchargement : .* sur /)).toBeVisible();
  // Alfred annonce la fin : l’état est relu.
  changed?.();
  expect(await screen.findByRole("button", { name: "Télécharger à nouveau" })).toBeVisible();
  await waitFor(() => expect(screen.queryByText(/n’est pas installée : en attendant/)).not.toBeInTheDocument());
});

it("Whisper : chaque niveau dit sa taille et ce qu’il apporte ; un niveau téléchargé se choisit tout de suite", async () => {
  const user = userEvent.setup();
  render();
  expect(await screen.findByText("Whisper large-v3-turbo")).toBeVisible();
  expect(screen.getByText("Conseillé")).toBeVisible();
  expect(screen.getByText(/Conseillé avec 32 Go de mémoire\./)).toBeVisible();
  expect(screen.getByText(/^74 Mo · Le plus rapide/)).toBeVisible();
  expect(screen.getByText(/Rapide et correct en français.*Version 5359861\./)).toBeVisible();
  expect(within(row("Whisper small")).getByText("Téléchargé")).toBeVisible();
  expect(within(row("Whisper tiny")).queryByText("Téléchargé")).not.toBeInTheDocument();
  // Le fichier indiqué à la main est celui qui sert.
  expect(screen.getByText(/\/m\/ggml\.bin/)).toBeVisible();
  expect(within(row("Fichier existant")).getByText("Utilisé")).toBeVisible();
  await pressRowAction(user, "Whisper small", "Utiliser Whisper small");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("voice.whisper.use", { level: "small" });
  await waitFor(() => expect(within(row("Whisper small")).getByText("Utilisé")).toBeVisible());
  expect(within(row("Fichier existant")).queryByText("Utilisé")).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Utiliser Whisper small" })).not.toBeInTheDocument();
});

it("Whisper : un niveau se télécharge par la source des modèles, avec sa progression, puis sert", async () => {
  const user = userEvent.setup();
  let changed: (() => void) | undefined;
  vi.mocked(onNativeEvent).mockImplementation((event, handler) => {
    if (event === "voice:whisper") changed = () => handler(null);
    return () => undefined;
  });
  render();
  await screen.findByText("Whisper large-v3-turbo");
  await pressRowAction(user, "Whisper large-v3-turbo", "Télécharger Whisper large-v3-turbo");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("voice.whisper.download", { level: "large-v3-turbo" });
  expect(await screen.findByText("Téléchargement : 300 Mo sur 1,5 Go.")).toBeVisible();
  // Un seul téléchargement à la fois.
  expect(screen.getByRole("button", { name: "Télécharger Whisper tiny" })).toBeDisabled();
  // Fin du téléchargement : Alfred choisit le niveau, l’interface relit les réglages.
  const reads = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === "voice.settings.get").length;
  const before = reads();
  levels.downloading = null;
  levels.levels[2] = { ...levels.levels[2], installed: true, revision: "5359861" };
  levels.current = "large-v3-turbo";
  config.whisperLevel = "large-v3-turbo";
  changed?.();
  await waitFor(() => expect(within(row("Whisper large-v3-turbo")).getByText("Utilisé")).toBeVisible());
  await waitFor(() => expect(reads()).toBe(before + 1));
});

it("Whisper : une erreur de téléchargement est lisible et se réessaie", async () => {
  levels.error = { level: "tiny", message: "127.0.0.1:9 est injoignable." };
  render();
  expect(await screen.findByText("Le téléchargement a échoué : 127.0.0.1:9 est injoignable.")).toBeVisible();
  expect(screen.getByRole("button", { name: "Réessayer Whisper tiny" })).toBeVisible();
});

it("Whisper : on revient d’un clic au fichier existant déjà indiqué", async () => {
  const user = userEvent.setup();
  config.whisperLevel = "small";
  levels.current = "small";
  render();
  await screen.findByText("Fichier existant");
  await pressRowAction(user, "Fichier existant", "Utiliser le fichier existant");
  await waitFor(() => expect(saved).toHaveLength(1));
  expect(saved[0]).toMatchObject({ whisperLevel: null, whisperModel: "/m/ggml.bin" });
});

it("Whisper : un fichier ggml existant remplace le niveau", async () => {
  const user = userEvent.setup();
  config.whisperLevel = "small";
  levels.current = "small";
  render();
  await screen.findByText("Fichier existant");
  await pressRowAction(user, "Fichier existant", "Modifier : Fichier existant");
  const field = within(await screen.findByRole("dialog", { name: "Fichier existant" })).getByRole("textbox", {
    name: /Chemin/,
  });
  await user.clear(field);
  await user.type(field, "/autre/ggml-medium.bin{Enter}");
  await waitFor(() => expect(saved).toHaveLength(1));
  expect(saved[0]).toMatchObject({ whisperLevel: null, whisperModel: "/autre/ggml-medium.bin" });
});

it("Whisper : passer d’un niveau téléchargé à l’autre, puis en supprimer un après confirmation", async () => {
  const user = userEvent.setup();
  levels.levels[0] = { ...levels.levels[0], installed: true, revision: "5359861" };
  levels.current = "small";
  config.whisperLevel = "small";
  render();
  await screen.findByText("Whisper tiny");
  await pressRowAction(user, "Whisper tiny", "Utiliser Whisper tiny");
  await waitFor(() => expect(within(row("Whisper tiny")).getByText("Utilisé")).toBeVisible());
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "voice.whisper.download")).toHaveLength(0);
  // Supprimer small : une confirmation d’abord ; « Annuler » ne supprime rien.
  await pressRowAction(user, "Whisper small", "Supprimer Whisper small");
  const dialog = await screen.findByRole("alertdialog", { name: "Supprimer Whisper small ?" });
  expect(within(dialog).getByText(/465 Mo\) est effacé de cet ordinateur/)).toBeVisible();
  await user.click(within(dialog).getByRole("button", { name: "Annuler" }));
  expect(vi.mocked(invoke)).not.toHaveBeenCalledWith("voice.whisper.remove", expect.anything());
  await pressRowAction(user, "Whisper small", "Supprimer Whisper small");
  await user.click(
    within(await screen.findByRole("alertdialog", { name: "Supprimer Whisper small ?" })).getByRole("button", {
      name: "Supprimer",
    }),
  );
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("voice.whisper.remove", { level: "small" });
  expect(await screen.findByRole("button", { name: "Télécharger Whisper small" })).toBeInTheDocument();
  expect(within(row("Whisper tiny")).getByText("Utilisé")).toBeVisible();
});

// Refonte des Réglages, 2.6 : l’état de la voix n’a qu’une source, `status`. Un autre réglage ne réécrit pas une copie
// périmée de la dictée par-dessus.
it("garde la dictée de l’état quand on change un autre réglage", async () => {
  const user = userEvent.setup();
  render();
  await screen.findByRole("button", { name: /Langue de la dictée/ });
  await waitFor(() => expect(useVoice.getState().status).toBeDefined());
  useVoice.setState({ status: { ...status(), dictation: false, readNotifications: true, pauseSendMs: 2000 } });
  expect(await screen.findByText("La dictée est bloquée : aucun micro ne s’ouvre.")).toBeVisible();
  await user.click(screen.getByRole("button", { name: /Langue de la dictée/ }));
  await user.click(await screen.findByRole("option", { name: "Anglais" }));
  await waitFor(() => expect(saved).toHaveLength(1));
  expect(saved[0]).toMatchObject({ language: "en", dictation: false, readNotifications: true, pauseSendMs: 2000 });
});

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
  HTMLElement.prototype.showPopover ??= () => {};
  HTMLElement.prototype.hidePopover ??= () => {};
});

import { invoke } from "../../lib/native";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useShell } from "../../shell/store";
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
const saved: unknown[] = [];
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
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    if (command === "voice.settings.set") {
      saved.push((args as { config: unknown }).config);
      return status();
    }
    if (command === "voice.settings.get") return config;
    if (command === "voice.status") return status();
    if (command === "voice.voices") return [];
    if (command === "voice.meetingMic.state")
      return { enabled: false, status: { state: "missing" }, platform: "macos" };
    throw new Error(`Commande inattendue : ${command}`);
  });
});

// Les modèles de la voix (dictée, voix d’Alfred) se choisissent dans Modèles d’IA : leurs essais sont dans
// aiModels/AiModelsSettings.test.tsx. La rubrique Voix garde ses préférences et y renvoie.
it("la rubrique Voix ne choisit plus de modèle : elle renvoie à Modèles d’IA, et dit quelle voix parle", async () => {
  const user = userEvent.setup();
  render();
  expect(
    await screen.findByText("La voix d’Alfred n’est pas installée : en attendant, la voix du système parle."),
  ).toBeVisible();
  expect(screen.queryByText(/Whisper/)).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Synthèse/ })).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /^Télécharger/ })).not.toBeInTheDocument();
  expect(vi.mocked(invoke).mock.calls.some(([command]) => String(command).startsWith("voice.whisper"))).toBe(false);
  await pressRowAction(user, "Modèles de la voix", "Choisir les modèles…");
  expect(useShell.getState().view.kind).toBe("settings");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modeles:autres");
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

it("un état de la voix non relu garde les valeurs déjà lues et dit la panne en tête, avec « Réessayer »", async () => {
  const user = userEvent.setup();
  useVoice.setState({
    status: { ...status(), dictation: false, readNotifications: false, pauseSendMs: 0 },
    statusError: undefined,
  });
  const answered = vi.mocked(invoke).getMockImplementation();
  let down = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "voice.status" && down) throw new Error("Le cœur ne répond pas.");
    return answered?.(command, args);
  });
  render();
  expect(await screen.findByText("État de la voix non lu")).toBeVisible();
  expect(screen.getByText("Le cœur ne répond pas.")).toBeVisible();
  // La dernière valeur connue reste : la dictée bloquée l’est toujours.
  expect(useVoice.getState().status?.dictation).toBe(false);
  expect(screen.getByText("La dictée est bloquée : aucun micro ne s’ouvre.")).toBeVisible();

  down = false;
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.queryByText("État de la voix non lu")).not.toBeInTheDocument());
  expect(useVoice.getState().statusError).toBeUndefined();
});

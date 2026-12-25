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

import { invoke, notifySystem, onNativeEvent } from "../../lib/native";
import { type FrameIdentity, handleFrameRequest } from "../../shell/frameBridge";
import { useNotifications } from "../../shell/notifications";
import { renderSections, renderWithSocle } from "../space/sections.test-helper";
import { DictationButton } from "./DictationButton";
import { useListensTab } from "./ListensTab";
import { useVoice } from "./store";

let preferences: { dictation: boolean; readNotifications: boolean };
const status = () => ({
  configured: true,
  listenError: null,
  speakError: null,
  listening: false,
  readReplies: true,
  enabled: true,
  qwenInstalled: true,
  ...preferences,
});

beforeEach(() => {
  preferences = { dictation: true, readNotifications: false };
  useVoice.setState({ status: undefined, dictation: "idle", partial: "", speaking: false });
  vi.mocked(onNativeEvent).mockReturnValue(() => undefined);
  vi.mocked(notifySystem).mockResolvedValue(true);
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    if (command === "voice.status") return status();
    if (command === "voice.settings.get") return { ...status(), language: "fr", ttsBackend: "qwen", voice: "" };
    if (command === "voice.voices") return [];
    if (command === "pill.live.settings") return { endSilenceMs: 900, idleSeconds: 0, bargeIn: true };
    if (command === "ai.providers") return { providers: [], service: null, default: { baseUrl: "", hasKey: false } };
    if (command === "ai.localModels") return { models: [] };
    if (command === "voice.preferences.set") {
      preferences = { ...preferences, ...(args as Partial<typeof preferences>) };
      return status();
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("bloquer la dictée retire le micro, sans couper la voix", async () => {
  const user = userEvent.setup();
  renderSections(useListensTab, "Voix");
  renderWithSocle(<DictationButton onTranscript={() => undefined} />);
  expect(await screen.findByRole("button", { name: "Dicter un message" })).toBeVisible();
  await user.click(await screen.findByRole("switch", { name: "Dictée" }));
  expect(invoke).toHaveBeenCalledWith("voice.preferences.set", { dictation: false });
  await waitFor(() => expect(screen.queryByRole("button", { name: "Dicter un message" })).not.toBeInTheDocument());
  expect(screen.getByRole("button", { name: "Couper la voix" })).toBeVisible();
  expect(screen.getByRole("switch", { name: "Dictée" })).not.toBeChecked();
});

it("une notification se montre et ne se lit pas, même avec l’ancien réglage allumé (AP-134)", async () => {
  preferences = { ...preferences, readNotifications: true };
  await useVoice.getState().refresh();
  useNotifications.setState({ items: [], toasts: [] });
  const page = { module: "essai", kind: "page", reference: "essai/page", instance: "p1" } as FrameIdentity;
  await handleFrameRequest(page, "shell.notify", { title: "Essai", description: "Bonjour" });
  expect(useNotifications.getState().items).toMatchObject([{ title: "Essai", description: "Bonjour" }]);
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command.startsWith("voice.speak"))).toEqual([]);
});

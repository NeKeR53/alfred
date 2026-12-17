import { render, screen, waitFor } from "@testing-library/react";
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
import { useNotifications } from "../../shell/notifications";
import { DictationButton } from "./DictationButton";
import { useVoice } from "./store";

let configured: boolean;
let enabled: boolean;
let pauseSendMs: number;
const status = () => ({
  configured,
  listenError: configured ? null : "Aucun modèle.",
  speakError: null,
  listening: false,
  readReplies: true,
  enabled,
  pauseSendMs,
  qwenInstalled: false,
});

beforeEach(() => {
  configured = true;
  enabled = true;
  pauseSendMs = 0;
  useNotifications.getState().clear();
  useVoice.setState({ status: undefined, statusError: undefined, dictation: "idle", partial: "", speaking: false });
  vi.mocked(onNativeEvent).mockReturnValue(() => undefined);
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    if (command === "voice.status") return status();
    if (command === "voice.listen.start") return null;
    if (command === "voice.listen.stop") return { text: "  Bonjour Alfred  " };
    if (command === "voice.listen.cancel") return null;
    if (command === "voice.enabled.set") {
      enabled = Boolean((args as { enabled: boolean }).enabled);
      return status();
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("sans modèle Whisper, aucun micro n’est proposé", async () => {
  configured = false;
  render(<DictationButton onTranscript={() => undefined} />);
  await waitFor(() => expect(useVoice.getState().status).toBeDefined());
  expect(screen.queryByRole("button", { name: "Dicter un message" })).not.toBeInTheDocument();
});

it("un clic ouvre le micro, un second rend la transcription nettoyée", async () => {
  const onTranscript = vi.fn();
  const user = userEvent.setup();
  render(<DictationButton onTranscript={onTranscript} />);
  await user.click(await screen.findByRole("button", { name: "Dicter un message" }));
  await user.click(await screen.findByRole("button", { name: "Terminer la dictée et envoyer" }));
  await waitFor(() => expect(onTranscript).toHaveBeenCalledWith("Bonjour Alfred"));
  expect(await screen.findByRole("button", { name: "Dicter un message" })).toBeVisible();
});

it("un micro qui ne s’ouvre pas est signalé et le bouton revient", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "voice.status") return status();
    if (command === "voice.listen.start") throw new Error("Le micro est déjà utilisé par la page notes/liste.");
    throw new Error(`Commande inattendue : ${command}`);
  });
  const user = userEvent.setup();
  render(<DictationButton onTranscript={() => undefined} />);
  await user.click(await screen.findByRole("button", { name: "Dicter un message" }));
  await waitFor(() =>
    expect(useNotifications.getState().items.at(0)?.description).toBe(
      "Le micro est déjà utilisé par la page notes/liste.",
    ),
  );
  expect(screen.getByRole("button", { name: "Dicter un message" })).toBeVisible();
});

it("couper la voix retire le micro ; la réactiver le rend", async () => {
  const user = userEvent.setup();
  render(<DictationButton onTranscript={() => undefined} />);
  await user.click(await screen.findByRole("button", { name: "Couper la voix" }));
  expect(await screen.findByRole("button", { name: "Activer la voix" })).toBeVisible();
  expect(screen.queryByRole("button", { name: "Dicter un message" })).not.toBeInTheDocument();
  expect(invoke).toHaveBeenCalledWith("voice.enabled.set", { enabled: false });
  await user.click(screen.getByRole("button", { name: "Activer la voix" }));
  expect(await screen.findByRole("button", { name: "Dicter un message" })).toBeVisible();
});

it("après avoir parlé, une pause assez longue termine la dictée et envoie le message", async () => {
  pauseSendMs = 400;
  const onTranscript = vi.fn();
  const user = userEvent.setup();
  render(<DictationButton onTranscript={onTranscript} />);
  await user.click(await screen.findByRole("button", { name: "Dicter un message" }));
  await screen.findByRole("button", { name: "Terminer la dictée et envoyer" });

  // Rien n’a encore été dit : le silence seul n’envoie rien.
  await new Promise((resolve) => setTimeout(resolve, 600));
  expect(onTranscript).not.toHaveBeenCalled();

  // On parle, puis on se tait : la pause envoie le message, sans clic.
  useVoice.setState({ heardAt: Date.now() });
  await waitFor(() => expect(onTranscript).toHaveBeenCalledWith("Bonjour Alfred"), { timeout: 2000 });
  expect(invoke).toHaveBeenCalledWith("voice.listen.stop");
});

const press = () => {
  const mac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
  const event = new KeyboardEvent("keydown", {
    key: "D",
    shiftKey: true,
    metaKey: mac,
    ctrlKey: !mac,
    cancelable: true,
  });
  window.dispatchEvent(event);
  return event;
};

it("Cmd+Maj+D ouvre la dictée, puis la termine et envoie", async () => {
  const onTranscript = vi.fn();
  render(<DictationButton onTranscript={onTranscript} />);
  await screen.findByRole("button", { name: "Dicter un message" });
  expect(press().defaultPrevented).toBe(true);
  await screen.findByRole("button", { name: "Terminer la dictée et envoyer" });
  press();
  await waitFor(() => expect(onTranscript).toHaveBeenCalledWith("Bonjour Alfred"));
  expect(onTranscript).toHaveBeenCalledTimes(1);
});

it("Cmd+Maj+D ne fait rien quand la voix est coupée", async () => {
  enabled = false;
  render(<DictationButton onTranscript={() => undefined} />);
  await screen.findByRole("button", { name: "Activer la voix" });
  expect(press().defaultPrevented).toBe(false);
  expect(vi.mocked(invoke)).not.toHaveBeenCalledWith("voice.listen.start");
});

it("un état de la voix jamais lu : le micro reste, inactif, et dit la panne", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "voice.status") throw new Error("Le cœur ne répond pas.");
    throw new Error(`Commande inattendue : ${command}`);
  });
  render(<DictationButton onTranscript={() => undefined} />);
  const mic = await screen.findByRole("button", { name: "Dicter un message" });
  expect(mic).toHaveAttribute("aria-disabled", "true");
  expect(mic).toHaveAccessibleDescription("État de la voix non lu : Le cœur ne répond pas.");
  expect(useVoice.getState().statusError).toBe("Le cœur ne répond pas.");
  await userEvent.setup().click(mic);
  expect(vi.mocked(invoke)).not.toHaveBeenCalledWith("voice.listen.start", expect.anything());
  expect(useVoice.getState().dictation).toBe("idle");
});

it("une relecture en échec garde le dernier état connu : le micro reste utilisable", async () => {
  useVoice.setState({ status: { ...status(), dictation: true, readNotifications: false }, statusError: undefined });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "voice.status") throw new Error("Le cœur ne répond pas.");
    throw new Error(`Commande inattendue : ${command}`);
  });
  render(<DictationButton onTranscript={() => undefined} />);
  await waitFor(() => expect(useVoice.getState().statusError).toBe("Le cœur ne répond pas."));
  expect(useVoice.getState().status?.enabled).toBe(true);
  expect(screen.getByRole("button", { name: "Dicter un message" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "Couper la voix" })).toBeVisible();
});

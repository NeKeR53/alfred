/**
 * Micro de réunion (AP-13) : la section de Réglages › Voix dit l’état détecté (installation, prêt, panne), garde la
 * dernière valeur connue et s’affiche même quand le cœur ne répond jamais. Une panne après un micro qui marchait
 * prévient l’utilisateur : la réunion ne l’entend plus.
 */
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  const handlers = new Map<string, Array<(payload: unknown) => void>>();
  return {
    handlers,
    emit(name: string, payload: unknown) {
      for (const handler of handlers.get(name) ?? []) handler(payload);
    },
  };
});

vi.mock("../../lib/native", () => ({
  inTauri: false,
  invoke: vi.fn(),
  notifySystem: vi.fn(async () => true),
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    native.handlers.set(name, [...(native.handlers.get(name) ?? []), handler]);
    return () =>
      native.handlers.set(
        name,
        (native.handlers.get(name) ?? []).filter((one) => one !== handler),
      );
  },
}));
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke, notifySystem } from "../../lib/native";
import { forgetLastKnown } from "../../shell/lastKnown";
import { useNotifications } from "../../shell/notifications";
import { renderSections } from "../space/sections.test-helper";
import { type MeetingMic, useMeetingMicSection, watchMeetingMic } from "./meetingMic";

const SWITCH = "Envoyer mon micro dans le micro de réunion";
let mic: MeetingMic;
let calls: { command: string; args: unknown }[];

beforeEach(() => {
  native.handlers.clear();
  forgetLastKnown();
  useNotifications.setState({ items: [], toasts: [] });
  calls = [];
  mic = { enabled: false, status: { state: "missing" }, platform: "macos" };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "voice.meetingMic.state") return mic;
    if (command === "voice.meetingMic.set") {
      const enabled = (args as { enabled: boolean }).enabled;
      mic = {
        ...mic,
        enabled,
        status: enabled
          ? { state: "active", device: "BlackHole 2ch", input: "Micro MacBook Pro" }
          : { state: "off", device: "BlackHole 2ch" },
      };
      return mic;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

const render = () => renderSections(() => [useMeetingMicSection()], "Voix");

it("sans micro virtuel, dit comment installer BlackHole, et l’interrupteur attend", async () => {
  render();
  expect(await screen.findByText("Installez un micro virtuel")).toBeInTheDocument();
  expect(screen.getByText(/brew install blackhole-2ch/)).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: SWITCH })).toBeDisabled();
});

it("sous Windows, dit d’installer VB-Cable", async () => {
  mic = { ...mic, platform: "windows" };
  render();
  expect(await screen.findByText(/Installez VB-Cable/)).toBeInTheDocument();
});

it("BlackHole trouvé : l’allumer envoie le micro, et dit quoi choisir dans l’app de réunion", async () => {
  const user = userEvent.setup();
  mic = { ...mic, status: { state: "off", device: "BlackHole 2ch" } };
  render();
  const toggle = await screen.findByRole("switch", { name: SWITCH });
  await waitFor(() => expect(toggle).toBeEnabled());
  expect(screen.getByText(/« BlackHole 2ch » est installé/)).toBeInTheDocument();
  await user.click(toggle);
  await waitFor(() => expect(toggle).toBeChecked());
  expect(calls.filter((call) => call.command === "voice.meetingMic.set").map((call) => call.args)).toEqual([
    { enabled: true },
  ]);
  expect(await screen.findByText("Prêt pour la réunion")).toBeInTheDocument();
  expect(screen.getByText(/« Micro MacBook Pro » part dans « BlackHole 2ch »/)).toBeInTheDocument();
});

it("une panne poussée par le cœur se voit tout de suite dans la section", async () => {
  mic = { enabled: true, status: { state: "active", device: "BlackHole 2ch", input: "Micro" }, platform: "macos" };
  render();
  expect(await screen.findByText("Prêt pour la réunion")).toBeInTheDocument();
  act(() =>
    native.emit("voice:meetingMic", {
      status: { state: "failed", device: "BlackHole 2ch", error: "« BlackHole 2ch » a disparu des sorties du système" },
      wasActive: true,
    }),
  );
  expect(await screen.findByText("La réunion ne vous entend plus")).toBeInTheDocument();
  expect(screen.getByText(/a disparu des sorties du système/)).toBeInTheDocument();
});

it("s’affiche tout de suite quand le cœur ne répond jamais, sans laisser changer un état inconnu", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  render();
  expect(screen.getByText("Micro de réunion")).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: SWITCH })).toBeDisabled();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("une lecture en panne se dit, avec « Réessayer »", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockRejectedValueOnce(new Error("base indisponible"));
  render();
  expect(await screen.findByText("Le micro de réunion n’a pas pu être lu")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  expect(await screen.findByText("Installez un micro virtuel")).toBeInTheDocument();
});

it("une panne après un micro qui marchait prévient l’utilisateur, puis dit le retour", () => {
  const stop = watchMeetingMic();
  native.emit("voice:meetingMic", {
    status: { state: "failed", device: "BlackHole 2ch", error: "le vrai micro s’est arrêté : débranché" },
    wasActive: true,
  });
  const lost = useNotifications.getState().items[0];
  expect(lost?.title).toBe("La réunion ne vous entend plus");
  expect(lost?.tone).toBe("error");
  expect(vi.mocked(notifySystem)).toHaveBeenCalledWith(
    "La réunion ne vous entend plus",
    expect.stringContaining("3 secondes"),
  );
  native.emit("voice:meetingMic", {
    status: { state: "active", device: "BlackHole 2ch", input: "Micro" },
    wasActive: false,
  });
  expect(useNotifications.getState().items[0]?.title).toBe("La réunion vous entend de nouveau");
  stop();
});

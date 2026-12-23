/**
 * Micro de réunion (AP-13) : Réglages › Voix › En réunion montre ce que la réunion entend (installation, prêt, panne),
 * garde la dernière valeur connue et s’affiche même quand le cœur ne répond jamais. Une panne après un micro qui marchait
 * prévient l’utilisateur : la réunion ne l’entend plus.
 */
import { act, screen, waitFor, within } from "@testing-library/react";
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
  openExternal: vi.fn(async () => undefined),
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

import { invoke, notifySystem, openExternal } from "../../lib/native";
import { forgetLastKnown } from "../../shell/lastKnown";
import { useNotifications } from "../../shell/notifications";
import { renderSections } from "../space/sections.test-helper";
import { useMeetingTab } from "./MeetingTab";
import { type MeetingMic, watchMeetingMic } from "./meetingMic";

const SEND = "Envoyer mon micro";
const HEARS = "La réunion entend Alfred";
const DEVICE = "BlackHole 2ch";
let mic: MeetingMic;
let calls: { command: string; args: unknown }[];

beforeEach(() => {
  native.handlers.clear();
  forgetLastKnown();
  useNotifications.setState({ items: [], toasts: [] });
  calls = [];
  mic = {
    enabled: false,
    status: { state: "missing" },
    alfred: { enabled: false, device: null },
    platform: "macos",
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "voice.meetingMic.state") return mic;
    if (command === "voice.meetingMic.set") {
      const patch = args as { mic?: boolean; alfred?: boolean };
      const enabled = patch.mic ?? mic.enabled;
      mic = {
        ...mic,
        enabled,
        alfred: { ...mic.alfred, enabled: patch.alfred ?? mic.alfred.enabled },
        status: enabled ? { state: "active", device: DEVICE, input: "Micro" } : { state: "off", device: DEVICE },
      };
      return mic;
    }
    // Le reste de la voix est en panne : l’onglet n’en dépend pas.
    throw new Error("La voix ne répond pas");
  });
});

const found = (): MeetingMic => ({
  ...mic,
  status: { state: "off", device: DEVICE },
  alfred: { enabled: false, device: DEVICE },
});
const render = () => renderSections(useMeetingTab, "Voix");
const chain = (name: string) => screen.findByRole("group", { name });

it("sans micro virtuel, dit ce qui manque et comment l’avoir ; rien à allumer", async () => {
  const user = userEvent.setup();
  render();
  expect(await screen.findByText("Il manque BlackHole, gratuit.")).toBeVisible();
  expect(screen.getByRole("button", { name: /brew install blackhole-2ch/ })).toBeVisible();
  expect(screen.queryByRole("switch", { name: SEND })).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Ouvrir son site" }));
  expect(vi.mocked(openExternal)).toHaveBeenCalledWith("https://existential.audio/blackhole/");
});

it("sous Windows, dit d’installer VB-Cable, puis de redémarrer", async () => {
  mic = { ...mic, platform: "windows" };
  render();
  expect(await screen.findByText(/Il manque VB-Cable.*redémarrez l’ordinateur/)).toBeVisible();
  expect(screen.queryByRole("button", { name: /brew/ })).not.toBeInTheDocument();
});

it("un micro virtuel désinstallé : ce qui est resté allumé peut s’éteindre", async () => {
  mic = { ...mic, enabled: true };
  const user = userEvent.setup();
  render();
  const send = await screen.findByRole("switch", { name: SEND });
  await waitFor(() => expect(send).toBeChecked());
  await user.click(send);
  await waitFor(() => expect(mic.enabled).toBe(false));
});

it("chaque voix a son interrupteur : Alfred parle dans la réunion sans votre micro", async () => {
  const user = userEvent.setup();
  mic = found();
  render();
  await chain("La réunion n’entend rien pour l’instant");
  const hears = screen.getByRole("switch", { name: HEARS });
  await waitFor(() => expect(hears).toBeEnabled());
  await user.click(hears);
  await chain("Ce que la réunion entend : Alfred");
  expect(screen.getByRole("switch", { name: SEND })).not.toBeChecked();
  expect(screen.getByText(`Dans Teams, Meet ou Zoom, prenez « ${DEVICE} » comme micro.`)).toBeVisible();
  await user.click(screen.getByRole("switch", { name: SEND }));
  await chain("Ce que la réunion entend : votre micro et Alfred");
  expect(calls.filter((call) => call.command === "voice.meetingMic.set").map((call) => call.args)).toEqual([
    { alfred: true },
    { mic: true },
  ]);
});

it("une panne poussée par le cœur se voit tout de suite", async () => {
  mic = { ...found(), enabled: true, status: { state: "active", device: DEVICE, input: "Micro" } };
  render();
  await chain("Ce que la réunion entend : votre micro");
  act(() =>
    native.emit("voice:meetingMic", {
      status: { state: "failed", device: DEVICE, error: `« ${DEVICE} » a disparu des sorties du système` },
      wasActive: true,
    }),
  );
  expect(await screen.findByText("La réunion ne vous entend plus")).toBeInTheDocument();
  expect(screen.getByText(/a disparu des sorties du système/)).toBeInTheDocument();
  await chain("La réunion n’entend rien pour l’instant");
});

it("s’affiche tout de suite quand le cœur ne répond jamais, sans laisser changer un état inconnu", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  render();
  expect(screen.getByText("Votre réunion")).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: SEND })).toBeDisabled();
  expect(screen.getByRole("switch", { name: HEARS })).toBeDisabled();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("une lecture en panne se dit, avec « Réessayer »", async () => {
  const user = userEvent.setup();
  const answer = vi.mocked(invoke).getMockImplementation();
  let isDown = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (isDown && command === "voice.meetingMic.state") throw new Error("base indisponible");
    return answer?.(command, args);
  });
  render();
  expect(await screen.findByText("Le micro de réunion n’a pas pu être lu")).toBeInTheDocument();
  isDown = false;
  const failed = screen.getByText("base indisponible").closest<HTMLElement>("[data-section]") as HTMLElement;
  await user.click(within(failed).getByRole("button", { name: "Réessayer" }));
  expect(await screen.findByText("Il manque BlackHole, gratuit.")).toBeInTheDocument();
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

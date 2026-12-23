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
});

import { invoke } from "../../lib/native";
import { forgetLastKnown } from "../../shell/lastKnown";
import { renderSections } from "../space/sections.test-helper";
import { type BackgroundSettings, useBackgroundSections } from "./BackgroundSettings";

const KEEP = "Garder Alfred en arrière-plan quand je ferme la fenêtre";
const LOGIN = "Ouvrir Alfred à l’ouverture de session";

let settings: BackgroundSettings;
let calls: { command: string; args: unknown }[];

beforeEach(() => {
  forgetLastKnown();
  calls = [];
  settings = { keepOnClose: true, launchAtLogin: false, launchAtLoginError: null };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "background.settings") return settings;
    if (command === "background.set") {
      settings = { ...settings, ...(args as Partial<BackgroundSettings>) };
      return settings;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("montre les deux réglages tels que le cœur les dit : arrière-plan allumé, ouverture de session éteinte", async () => {
  renderSections(useBackgroundSections);
  await waitFor(() => expect(screen.getByRole("switch", { name: KEEP })).toBeEnabled());
  expect(screen.getByRole("switch", { name: KEEP })).toBeChecked();
  expect(screen.getByRole("switch", { name: LOGIN })).not.toBeChecked();
  expect(screen.getByRole("switch", { name: LOGIN })).toBeEnabled();
});

it("s’affiche tout de suite quand le cœur ne répond jamais, sans laisser changer un état inconnu", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  renderSections(useBackgroundSections);
  const keep = screen.getByRole("switch", { name: KEEP });
  const elapsed = performance.now() - started;
  expect(keep).toBeDisabled();
  expect(screen.getByRole("switch", { name: LOGIN })).toBeDisabled();
  expect(screen.getByText(/Alfred démarre caché/)).toBeInTheDocument();
  expect(elapsed).toBeLessThan(1000);
});

it("éteint l’arrière-plan tout de suite et l’enregistre", async () => {
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  const keep = screen.getByRole("switch", { name: KEEP });
  await waitFor(() => expect(keep).toBeEnabled());
  await user.click(keep);
  await waitFor(() => expect(keep).not.toBeChecked());
  expect(calls.filter((call) => call.command === "background.set").map((call) => call.args)).toEqual([
    { keepOnClose: false },
  ]);
});

it("remet l’interrupteur quand le système refuse l’ouverture de session (SettingsPage le dit par un message)", async () => {
  let refused = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "background.settings") return settings;
    if (command === "background.set") {
      refused += 1;
      throw new Error("Le démarrage avec la session n’a pas pu être changé : refusé");
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  const login = screen.getByRole("switch", { name: LOGIN });
  await waitFor(() => expect(login).toBeEnabled());
  await user.click(login);
  await waitFor(() => expect(refused).toBe(1));
  await waitFor(() => expect(screen.getByRole("switch", { name: LOGIN })).not.toBeChecked());
});

it("dit que l’ouverture de session n’a pas pu être lue, sans la montrer éteinte qu’on rallumerait à l’aveugle", async () => {
  settings = { keepOnClose: true, launchAtLogin: null, launchAtLoginError: "agent de lancement illisible" };
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  expect(await screen.findByText("Démarrage avec la session non lu")).toBeInTheDocument();
  expect(screen.getByText("agent de lancement illisible")).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: LOGIN })).toBeDisabled();
  // L’autre réglage reste utilisable.
  expect(screen.getByRole("switch", { name: KEEP })).toBeEnabled();

  settings = { keepOnClose: true, launchAtLogin: true, launchAtLoginError: null };
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.getByRole("switch", { name: LOGIN })).toBeChecked());
  expect(screen.queryByText("Démarrage avec la session non lu")).not.toBeInTheDocument();
});

it("dit qu’un cœur en panne n’a rien laissé lire, et relit sur Réessayer", async () => {
  let fail = true;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "background.settings") {
      if (fail) throw new Error("cœur injoignable");
      return settings;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  expect(await screen.findByText("Réglages de l’arrière-plan non lus")).toBeInTheDocument();
  expect(screen.getByText("cœur injoignable")).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: KEEP })).toBeDisabled();

  fail = false;
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.getByRole("switch", { name: KEEP })).toBeEnabled());
  expect(screen.queryByText("Réglages de l’arrière-plan non lus")).not.toBeInTheDocument();
});

it("montre les interrupteurs tout de suite quand le cœur ne répond jamais, sans le laisser changer", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  renderSections(useBackgroundSections);
  expect(screen.getByRole("switch", { name: KEEP })).toBeDisabled();
  expect(performance.now() - started).toBeLessThan(1000);
});

import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke } from "../../../lib/native";
import { forgetLastKnown } from "../../../shell/lastKnown";
import { useShell } from "../../../shell/store";
import { useWelcome } from "../../../shell/welcome/store";
import type { BackgroundSettings } from "../../background/settings";
import { renderSections } from "../../space/sections.test-helper";
import { useSystemRubric } from "./system";

const closing = () => within(screen.getByRole("radiogroup", { name: "Quand je ferme la fenêtre" }));
const starting = () => within(screen.getByRole("radiogroup", { name: "Quand l’ordinateur démarre" }));
const stays = () => closing().getByRole("radio", { name: "Alfred reste là" });
const stops = () => closing().getByRole("radio", { name: "Alfred s’arrête" });
const startsToo = () => starting().getByRole("radio", { name: "Alfred démarre aussi" });
const byMyself = () => starting().getByRole("radio", { name: "J’ouvre Alfred moi-même" });

let settings: BackgroundSettings;
let calls: { command: string; args: unknown }[];

beforeEach(() => {
  forgetLastKnown();
  useShell.setState({ profile: "user", creatorAccess: null });
  calls = [];
  settings = { keepOnClose: true, launchAtLogin: false, launchAtLoginError: null, home: null };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "background.settings") return settings;
    if (command === "settings.set") return null;
    if (command === "background.set") {
      settings = { ...settings, ...(args as Partial<BackgroundSettings>) };
      return settings;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("montre les deux réglages tels que le cœur les dit", async () => {
  renderSections(useSystemRubric);
  await waitFor(() => expect(stays()).toBeChecked());
  expect(byMyself()).toBeChecked();
  expect(startsToo()).toBeEnabled();
});

it("s’affiche tout de suite quand le cœur ne répond jamais : aucun état inconnu n’est montré choisi", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  renderSections(useSystemRubric);
  for (const choice of [stays(), stops(), startsToo(), byMyself()]) {
    expect(choice).toBeDisabled();
    expect(choice).not.toBeChecked();
  }
  expect(performance.now() - started).toBeLessThan(1000);
});

it("sous Windows, choisit où vit Alfred ; ailleurs, ce choix n’existe pas", async () => {
  const user = userEvent.setup();
  settings = { ...settings, home: "clock" };
  renderSections(useSystemRubric);
  const lives = () => within(screen.getByRole("radiogroup", { name: "Alfred vit" }));
  await waitFor(() => expect(lives().getByRole("radio", { name: "Près de l’heure" })).toBeChecked());
  await user.click(lives().getByRole("radio", { name: "Avec mes applications" }));
  await waitFor(() => expect(lives().getByRole("radio", { name: "Avec mes applications" })).toBeChecked());
  expect(calls.filter((call) => call.command === "background.set").map((call) => call.args)).toEqual([{ home: "bar" }]);
});

it("sans barre des tâches, le choix de la place ne se montre pas", async () => {
  renderSections(useSystemRubric);
  await waitFor(() => expect(stays()).toBeChecked());
  expect(screen.queryByRole("radiogroup", { name: "Alfred vit" })).not.toBeInTheDocument();
});

it("arrête Alfred avec sa fenêtre : le choix se voit tout de suite et s’enregistre", async () => {
  const user = userEvent.setup();
  renderSections(useSystemRubric);
  await waitFor(() => expect(stops()).toBeEnabled());
  await user.click(stops());
  await waitFor(() => expect(stops()).toBeChecked());
  expect(calls.filter((call) => call.command === "background.set").map((call) => call.args)).toEqual([
    { keepOnClose: false },
  ]);
});

it("rend le choix d’avant quand le système refuse l’ouverture de session", async () => {
  let refused = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "background.settings") return settings;
    refused += 1;
    throw new Error("Le démarrage avec la session n’a pas pu être changé : refusé");
  });
  const user = userEvent.setup();
  renderSections(useSystemRubric);
  await waitFor(() => expect(startsToo()).toBeEnabled());
  await user.click(startsToo());
  await waitFor(() => expect(refused).toBe(1));
  await waitFor(() => expect(byMyself()).toBeChecked());
});

it("dit que l’ouverture de session n’a pas pu être lue, et relit sur Réessayer", async () => {
  settings = { keepOnClose: true, launchAtLogin: null, launchAtLoginError: "agent de lancement illisible", home: null };
  const user = userEvent.setup();
  renderSections(useSystemRubric);
  expect(await screen.findByText("agent de lancement illisible")).toBeInTheDocument();
  expect(startsToo()).toBeDisabled();
  expect(byMyself()).not.toBeChecked();
  // L’autre réglage reste utilisable.
  expect(stays()).toBeEnabled();

  settings = { keepOnClose: true, launchAtLogin: true, launchAtLoginError: null, home: null };
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(startsToo()).toBeChecked());
  expect(screen.queryByText("agent de lancement illisible")).not.toBeInTheDocument();
});

it("dit qu’un cœur en panne n’a rien laissé lire, et relit sur Réessayer", async () => {
  let fail = true;
  vi.mocked(invoke).mockImplementation(async () => {
    if (fail) throw new Error("cœur injoignable");
    return settings;
  });
  const user = userEvent.setup();
  renderSections(useSystemRubric);
  expect(await screen.findByText("cœur injoignable")).toBeInTheDocument();
  expect(stays()).toBeDisabled();
  fail = false;
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(stays()).toBeChecked());
});

it("créer demande le droit d’écrire : sans lui, le choix dit pourquoi et se vérifie ici", async () => {
  const user = userEvent.setup();
  const checkCreatorAccess = vi.fn(async () =>
    useShell.setState({ creatorAccess: { allowed: true, reason: null, marketplaces: {} } }),
  );
  useShell.setState({ creatorAccess: { allowed: false, reason: "none", marketplaces: {} }, checkCreatorAccess });
  renderSections(useSystemRubric);
  const create = () => screen.getByRole("radio", { name: "Mes pages, et en créer" });
  expect(create()).toBeDisabled();
  expect(screen.getByText(/où vous avez le droit d’écrire/)).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Vérifier mes droits" }));
  await waitFor(() => expect(create()).toBeEnabled());
  await user.click(create());
  await waitFor(() => expect(useShell.getState().profile).toBe("creator"));
});

it("« Revoir l’accueil » relance le parcours, l’espace ouvert", async () => {
  const user = userEvent.setup();
  renderSections(useSystemRubric);
  await user.click(screen.getByRole("button", { name: "Revoir l’accueil" }));
  expect(useWelcome.getState()).toMatchObject({ active: true, replay: true });
});

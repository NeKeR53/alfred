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
import type { LiveSettings, ShortcutStatus } from "../pill/api";
import { renderSections } from "../space/sections.test-helper";
import { type BackgroundSettings, useBackgroundSections } from "./BackgroundSettings";

const KEEP = "Garder Alfred en arrière-plan quand je ferme la fenêtre";
const LOGIN = "Ouvrir Alfred à l’ouverture de session";

const PILL = /Changer le raccourci : Raccourci de la pastille/;
const ACTIVITIES = "Montrer ce qu’Alfred fait en arrière-plan";
const MEETING = /Changer le raccourci : Répondre en réunion/;

let settings: BackgroundSettings;
let calls: { command: string; args: unknown }[];
let pill: ShortcutStatus;
let meeting: ShortcutStatus;
let showActivities: boolean | Error;
let live: LiveSettings | Error;

/** Les réglages de la conversation vocale continue (AP-12) ; `undefined` pour une autre commande. */
function liveCommand(command: string, args: unknown): LiveSettings | undefined {
  if (command === "pill.live.settings") {
    if (live instanceof Error) throw live;
    return live;
  }
  if (command === "pill.live.setSettings") {
    if (live instanceof Error) throw live;
    live = { ...live, ...(args as Partial<LiveSettings>) };
    return live;
  }
  return undefined;
}

/** Le raccourci de la pastille, tel que le cœur le garde ; `undefined` pour une autre commande. */
function pillCommand(command: string, args: unknown): ShortcutStatus | undefined {
  if (command === "pill.meetingShortcut.get") return meeting;
  if (command === "pill.meetingShortcut.set") {
    meeting = { ...meeting, shortcut: (args as { shortcut: string }).shortcut };
    return meeting;
  }
  if (command === "pill.shortcut.get") return pill;
  if (command === "pill.shortcut.set") {
    pill = { ...pill, shortcut: (args as { shortcut: string }).shortcut };
    return pill;
  }
  return undefined;
}

/** Le réglage des activités de la pastille (AP-10) ; `undefined` pour une autre commande. */
function activitiesCommand(command: string, args: unknown): { show: boolean } | undefined {
  if (command === "pill.activities.settings") {
    if (showActivities instanceof Error) throw showActivities;
    return { show: showActivities };
  }
  if (command === "pill.activities.setShow") {
    showActivities = (args as { show: boolean }).show;
    return { show: showActivities };
  }
  return undefined;
}

beforeEach(() => {
  forgetLastKnown();
  calls = [];
  settings = { keepOnClose: true, launchAtLogin: false, launchAtLoginError: null };
  pill = { shortcut: "Alt+Space", default: "Alt+Space", active: true, error: null };
  meeting = { shortcut: "Alt+Shift+Space", default: "Alt+Shift+Space", active: true, error: null };
  showActivities = true;
  live = { endSilenceMs: 900, idleSeconds: 30, bargeIn: true };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    const voiceTalk = liveCommand(command, args);
    if (voiceTalk) return voiceTalk;
    const shortcut = pillCommand(command, args);
    if (shortcut) return shortcut;
    const activities = activitiesCommand(command, args);
    if (activities) return activities;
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
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const shortcut = pillCommand(command, args);
    if (shortcut) return shortcut;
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
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const voiceTalk = liveCommand(command, args);
    if (voiceTalk) return voiceTalk;
    const shortcut = pillCommand(command, args);
    if (shortcut) return shortcut;
    const activities = activitiesCommand(command, args);
    if (activities) return activities;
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

it("montre le raccourci de la pastille et en enregistre un autre, pris par le système tout de suite", async () => {
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  const button = await screen.findByRole("button", { name: PILL });
  await waitFor(() => expect(button).toBeEnabled());
  expect(button).toHaveAccessibleName(/^(⌥SPACE|Alt\+Espace)/);
  await user.click(button);
  await user.keyboard("{Meta>}{Shift>}k{/Shift}{/Meta}");
  await waitFor(() =>
    expect(calls.filter((call) => call.command === "pill.shortcut.set").map((call) => call.args)).toEqual([
      { shortcut: "Mod+Shift+K" },
    ]),
  );
  // « Rétablir » remet Alt+Espace, que l’enregistreur de touches ne prend pas (il veut Mod ou Ctrl).
  await user.click(await screen.findByRole("button", { name: /Rétablir/ }));
  await waitFor(() =>
    expect(calls.filter((call) => call.command === "pill.shortcut.set").at(-1)?.args).toEqual({
      shortcut: "Alt+Space",
    }),
  );
});

it("dit pourquoi le raccourci de la pastille n’est pas actif, sans le cacher", async () => {
  pill = {
    shortcut: "Alt+Space",
    default: "Alt+Space",
    active: false,
    error: "Le raccourci Alt+Space n’a pas pu être pris : une autre app l’utilise peut-être (déjà pris).",
  };
  renderSections(useBackgroundSections);
  expect(await screen.findByText("Le raccourci n’est pas actif")).toBeInTheDocument();
  expect(screen.getByText(/une autre app l’utilise peut-être/)).toBeInTheDocument();
  // Il reste réglable : un autre raccourci peut être libre.
  expect(screen.getByRole("button", { name: PILL })).toBeEnabled();
});

it("refuse un raccourci de la pastille déjà pris par une action de l’app", async () => {
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  const button = await screen.findByRole("button", { name: PILL });
  await waitFor(() => expect(button).toBeEnabled());
  await user.click(button);
  // ⌘K (Ctrl+K hors macOS) ouvre la palette de commandes.
  await user.keyboard("{Meta>}k{/Meta}");
  expect(await screen.findByText(/Palette de commandes/)).toBeInTheDocument();
  expect(calls.some((call) => call.command === "pill.shortcut.set")).toBe(false);
});

it("montre la section de la pastille tout de suite quand le cœur ne répond jamais, raccourci bloqué", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  renderSections(useBackgroundSections);
  expect(screen.getByRole("button", { name: PILL })).toBeDisabled();
  expect(screen.getByText(/Parlez à Alfred sans ouvrir sa fenêtre/)).toBeInTheDocument();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("montre les activités dans la pastille par défaut, et les cache dès que l’interrupteur s’éteint", async () => {
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  const toggle = await screen.findByRole("switch", { name: ACTIVITIES });
  await waitFor(() => expect(toggle).toBeEnabled());
  expect(toggle).toBeChecked();
  await user.click(toggle);
  await waitFor(() => expect(toggle).not.toBeChecked());
  expect(calls.filter((call) => call.command === "pill.activities.setShow").map((call) => call.args)).toEqual([
    { show: false },
  ]);
});

it("dit que le réglage des activités n’a pas pu être lu, sans cacher celui du raccourci, et relit sur Réessayer", async () => {
  showActivities = new Error("base indisponible");
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  expect(await screen.findByText("Le réglage des activités n’a pas pu être lu")).toBeInTheDocument();
  expect(screen.getByText("base indisponible")).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: ACTIVITIES })).toBeDisabled();
  await waitFor(() => expect(screen.getByRole("button", { name: PILL })).toBeEnabled());

  showActivities = false;
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.getByRole("switch", { name: ACTIVITIES })).toBeEnabled());
  expect(screen.getByRole("switch", { name: ACTIVITIES })).not.toBeChecked();
  expect(screen.queryByText("Le réglage des activités n’a pas pu être lu")).not.toBeInTheDocument();
});

it("montre l’interrupteur des activités tout de suite quand le cœur ne répond jamais, sans le laisser changer", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  renderSections(useBackgroundSections);
  expect(screen.getByRole("switch", { name: ACTIVITIES })).toBeDisabled();
  expect(performance.now() - started).toBeLessThan(1000);
});

const SILENCE = /Fin d’une phrase/;
const IDLE = /Arrêt sans parole/;
const BARGE_IN = "Couper Alfred en parlant";

it("montre la conversation à la voix (AP-12) telle que le cœur la garde, et enregistre chaque choix tout de suite", async () => {
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  const silence = await screen.findByRole("button", { name: SILENCE });
  await waitFor(() => expect(silence).toBeEnabled());
  expect(silence).toHaveTextContent("0,9 seconde");
  expect(screen.getByRole("button", { name: IDLE })).toHaveTextContent("30 secondes");
  expect(screen.getByRole("switch", { name: BARGE_IN })).toBeChecked();
  expect(screen.getByText(/Appuyez deux fois sur le raccourci/)).toBeInTheDocument();

  await user.click(silence);
  await user.click(await screen.findByRole("option", { name: "1,6 seconde" }));
  await waitFor(() => expect(screen.getByRole("button", { name: SILENCE })).toHaveTextContent("1,6 seconde"));
  await user.click(screen.getByRole("button", { name: IDLE }));
  await user.click(await screen.findByRole("option", { name: "Jamais" }));
  await user.click(screen.getByRole("switch", { name: BARGE_IN }));
  await waitFor(() => expect(screen.getByRole("switch", { name: BARGE_IN })).not.toBeChecked());
  expect(calls.filter((call) => call.command === "pill.live.setSettings").map((call) => call.args)).toEqual([
    { endSilenceMs: 1600 },
    { idleSeconds: 0 },
    { bargeIn: false },
  ]);
});

it("dit que la conversation à la voix n’a pas pu être lue, sans rien laisser changer, et relit sur Réessayer", async () => {
  live = new Error("base indisponible");
  const user = userEvent.setup();
  renderSections(useBackgroundSections);
  expect(
    await screen.findByText("Les réglages de la conversation à la voix n’ont pas pu être lus"),
  ).toBeInTheDocument();
  expect(screen.getByRole("switch", { name: BARGE_IN })).toBeDisabled();
  expect(screen.getByRole("button", { name: SILENCE })).toBeDisabled();
  // Une erreur n’est pas une absence : aucun défaut ne se fait passer pour la valeur gardée.
  expect(calls.some((call) => call.command === "pill.live.setSettings")).toBe(false);

  live = { endSilenceMs: 1200, idleSeconds: 60, bargeIn: false };
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.getByRole("switch", { name: BARGE_IN })).toBeEnabled());
  expect(screen.getByRole("switch", { name: BARGE_IN })).not.toBeChecked();
  expect(screen.getByRole("button", { name: SILENCE })).toHaveTextContent("1,2 seconde");
  expect(screen.getByRole("button", { name: IDLE })).toHaveTextContent("1 minute");
});

it("montre la conversation à la voix tout de suite quand le cœur ne répond jamais, sans la laisser changer", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  renderSections(useBackgroundSections);
  expect(screen.getByRole("switch", { name: BARGE_IN })).toBeDisabled();
  expect(screen.getByRole("button", { name: SILENCE })).toBeDisabled();
  expect(screen.getByRole("button", { name: IDLE })).toBeDisabled();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("règle le raccourci « Répondre en réunion » à part, sans prendre celui de la pastille (AP-13)", async () => {
  const user = userEvent.setup();
  pill = { ...pill, shortcut: "Mod+Shift+K" };
  renderSections(useBackgroundSections);
  const button = await screen.findByRole("button", { name: MEETING });
  await waitFor(() => expect(button).toBeEnabled());
  expect(screen.getByText(/Un second appui ou Échap annule/)).toBeInTheDocument();
  await user.click(button);
  // Le raccourci de la pastille est refusé en la nommant ; la saisie continue.
  await user.keyboard("{Meta>}{Shift>}k{/Shift}{/Meta}");
  expect(await screen.findByText(/Déjà pris par « Raccourci de la pastille »/)).toBeInTheDocument();
  expect(calls.some((call) => call.command === "pill.meetingShortcut.set")).toBe(false);
  await user.keyboard("{Meta>}{Shift>}j{/Shift}{/Meta}");
  await waitFor(() =>
    expect(calls.filter((call) => call.command === "pill.meetingShortcut.set").map((call) => call.args)).toEqual([
      { shortcut: "Mod+Shift+J" },
    ]),
  );
  expect(calls.some((call) => call.command === "pill.shortcut.set")).toBe(false);
});

it("dit pourquoi le raccourci « Répondre en réunion » n’est pas actif, et le laisse réglable", async () => {
  meeting = {
    ...meeting,
    active: false,
    error: "Le raccourci Alt+Shift+Space n’a pas pu être pris : une autre app l’utilise peut-être.",
  };
  renderSections(useBackgroundSections);
  expect(await screen.findByText("Le raccourci « Répondre en réunion » n’est pas actif")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: MEETING })).toBeEnabled();
});

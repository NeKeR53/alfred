import { act, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../lib/native");

import type { PillShortcuts } from "../features/pill/core";
import { useShortcutsRubric } from "../features/settings/ShortcutSettings";
import { renderSections } from "../features/space/sections.test-helper";
import { invoke } from "../lib/native";
import { forgetLastKnown } from "./lastKnown";
import { useNotifications } from "./notifications";
import { isMac, shortcutOf, shortcutOwner, useShortcut, useShortcuts } from "./shortcuts";

let stored: unknown;
let refuse: boolean;
let pill: PillShortcuts | Error;
let pillCalls: { command: string; args: unknown }[];

const status = (keys: string, error: string | null = null) => ({
  shortcut: keys,
  default: keys,
  active: keys !== "" && !error,
  error,
});
const pillDefaults = (): PillShortcuts => ({
  pill: status("Alt+Space"),
  dictate: status(""),
  write: status("Alt+Shift+E"),
  live: status("Alt+Shift+C"),
  bar: status("Alt+Shift+P"),
  meeting: status("Alt+Shift+Space"),
});

beforeEach(() => {
  stored = null;
  refuse = false;
  pill = pillDefaults();
  pillCalls = [];
  forgetLastKnown();
  useShortcuts.setState({ custom: {}, loaded: false });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "settings.get") return stored as never;
    if (command === "settings.set") {
      if (refuse) throw new Error("disque plein");
      stored = (args as { value: unknown }).value;
      return null as never;
    }
    if (command.startsWith("pill.shortcuts.")) {
      pillCalls.push({ command, args });
      if (command === "pill.shortcuts.pause") return null as never;
      if (pill instanceof Error) throw pill;
      if (command === "pill.shortcuts.set") {
        if (refuse) throw new Error("disque plein");
        const { id, shortcut } = args as { id: keyof PillShortcuts; shortcut: string };
        pill = { ...pill, [id]: { ...pill[id], shortcut, active: shortcut !== "" } };
      }
      return pill as never;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

const mod = () => (isMac() ? { metaKey: true } : { ctrlKey: true });
const press = (init: KeyboardEventInit) => {
  const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  (document.activeElement ?? document.body).dispatchEvent(event);
  return event;
};

it("garde les raccourcis changés, et rien pour la valeur par défaut", async () => {
  stored = { palette: "Mod+J", inconnu: "Mod+U", dictation: 3 };
  await useShortcuts.getState().load();
  expect(shortcutOf("palette")).toBe("Mod+J");
  expect(shortcutOf("dictation")).toBe("Mod+Shift+D");
  await useShortcuts.getState().set("renameConversation", null);
  expect(stored).toEqual({ palette: "Mod+J", renameConversation: null });
  await useShortcuts.getState().set("palette", "Mod+K");
  expect(stored).toEqual({ renameConversation: null });
});

it("écrire avant la première lecture n’efface pas les autres raccourcis", async () => {
  stored = { palette: "Mod+J" };
  await useShortcuts.getState().set("dictation", "Mod+Alt+D");
  expect(stored).toEqual({ palette: "Mod+J", dictation: "Mod+Alt+D" });
});

it("un refus rend l’ancien raccourci", async () => {
  await useShortcuts.getState().load();
  refuse = true;
  await expect(useShortcuts.getState().set("palette", "Mod+J")).rejects.toThrow("disque plein");
  expect(shortcutOf("palette")).toBe("Mod+K");
});

it("nomme l’action qui a déjà la combinaison, fixe ou non", () => {
  expect(shortcutOwner("Mod+N", "palette", {})).toBe("Ouvrir Alfred");
  expect(shortcutOwner("Mod+N", "palette", { newConversation: "Mod+J" })).toBeUndefined();
  expect(shortcutOwner("Mod+F", "palette", {})).toBe("Chercher dans la page");
  expect(shortcutOwner("Mod+K", "palette", {})).toBeUndefined();
});

it("l’écouteur suit le raccourci choisi ; retiré, il ne répond plus", async () => {
  const action = vi.fn();
  renderHook(() => useShortcut("dictation", action));
  await useShortcuts.getState().set("dictation", "Mod+J");
  expect(press({ key: "D", code: "KeyD", shiftKey: true, ...mod() }).defaultPrevented).toBe(false);
  press({ key: "j", code: "KeyJ", ...mod() });
  expect(action).toHaveBeenCalledTimes(1);
  await useShortcuts.getState().set("dictation", null);
  press({ key: "j", code: "KeyJ", ...mod() });
  expect(action).toHaveBeenCalledTimes(1);
});

it("Réglages › Raccourcis : on appuie sur les touches, un conflit est refusé", async () => {
  const user = userEvent.setup();
  renderSections(useShortcutsRubric, "Raccourcis");
  // `tests/setup.ts` rend Socle en macOS.
  const socleMod = { metaKey: true };
  const button = () => screen.getByRole("button", { name: /Changer le raccourci : Dicter un message/ });
  await user.click(button());
  press({ key: "n", code: "KeyN", ...socleMod });
  expect(await screen.findByText(/Déjà pris par « Ouvrir Alfred »/)).toBeVisible();
  press({ key: "J", code: "KeyJ", shiftKey: true, ...socleMod });
  await waitFor(() => expect(stored).toEqual({ dictation: "Mod+Shift+J" }));
  await user.click(screen.getByRole("button", { name: "Rétablir le raccourci par défaut de Dicter un message" }));
  await waitFor(() => expect(stored).toBeNull());
});

const pillButton = (label: string) =>
  screen.getByRole("button", { name: new RegExp(`Changer le raccourci : ${label}`) });
const pillSaves = () => pillCalls.filter((call) => call.command === "pill.shortcuts.set").map((call) => call.args);
const pauses = () =>
  pillCalls
    .filter((call) => call.command === "pill.shortcuts.pause")
    .map((call) => (call.args as { paused: boolean }).paused);

it("montre un raccourci par action, tous là d’office, et change celui d’une action (AP-34, AP-71)", async () => {
  const user = userEvent.setup();
  renderSections(useShortcutsRubric, "Raccourcis");
  await waitFor(() => expect(pillButton("Dicter à Alfred")).toBeEnabled());
  for (const [label, keys] of [
    ["Dicter à Alfred", "⌥Espace"],
    ["Écrire à Alfred", "⌥⇧E"],
    ["Parler en continu", "⌥⇧C"],
    ["Voir les agents", "⌥⇧P"],
    ["Répondre en réunion", "⌥⇧Espace"],
  ] as const)
    expect(pillButton(label)).toHaveTextContent(keys);
  // La seconde touche pour dicter se choisit ici : aucune d’office.
  expect(pillButton("Dicter, autre touche")).toHaveTextContent("Choisir…");

  await user.click(pillButton("Écrire à Alfred"));
  // Pendant la saisie, le cœur rend les raccourcis au système : la touche pressée se lit au lieu d’agir.
  await waitFor(() => expect(pauses()).toEqual([true]));
  press({ key: "\u00a0", code: "Space", altKey: true });
  expect(await screen.findByText(/Déjà pris par « Dicter à Alfred »/)).toBeVisible();
  press({ key: "k", code: "KeyK", metaKey: true });
  expect(await screen.findByText(/Déjà pris par « Rechercher »/)).toBeVisible();
  expect(pillSaves()).toEqual([]);
  press({ key: "∂", code: "KeyD", altKey: true });
  await waitFor(() => expect(pillSaves()).toEqual([{ id: "write", shortcut: "Alt+D" }]));
  await waitFor(() => expect(pauses()).toEqual([true, false]));
  expect(pillButton("Écrire à Alfred")).toHaveTextContent("⌥D");
});

it("garde la seconde touche pour dicter que l’utilisateur avait choisie", async () => {
  pill = { ...pillDefaults(), dictate: { ...status(""), shortcut: "Alt+D", active: true } };
  renderSections(useShortcutsRubric, "Raccourcis");
  await waitFor(() => expect(pillButton("Dicter, autre touche")).toHaveTextContent("⌥D"));
});

it("saisit de nouveau ⌥ Espace, et retire un raccourci de la pastille", async () => {
  pill = { ...pillDefaults(), pill: { ...status("Alt+Space"), shortcut: "Mod+Shift+K" } };
  const user = userEvent.setup();
  renderSections(useShortcutsRubric, "Raccourcis");
  await waitFor(() => expect(pillButton("Dicter à Alfred")).toBeEnabled());
  await user.click(pillButton("Dicter à Alfred"));
  press({ key: "\u00a0", code: "Space", altKey: true });
  await waitFor(() => expect(pillSaves()).toEqual([{ id: "pill", shortcut: "Alt+Space" }]));
  await user.click(pillButton("Répondre en réunion"));
  press({ key: "Backspace", code: "Backspace" });
  await waitFor(() => expect(pillSaves().at(-1)).toEqual({ id: "meeting", shortcut: "" }));
  await waitFor(() => expect(pillButton("Répondre en réunion")).toHaveTextContent("Choisir…"));
});

it("un raccourci de la fenêtre ne prend pas la touche d’une action de la pastille", async () => {
  pill = { ...pillDefaults(), live: { ...status(""), shortcut: "Mod+Shift+L", active: true } };
  const user = userEvent.setup();
  renderSections(useShortcutsRubric, "Raccourcis");
  await waitFor(() => expect(pillButton("Parler en continu")).toHaveTextContent("⌘⇧L"));
  await user.click(screen.getByRole("button", { name: /Changer le raccourci : Dicter un message/ }));
  press({ key: "L", code: "KeyL", shiftKey: true, metaKey: true });
  expect(await screen.findByText(/Déjà pris par « Parler en continu »/)).toBeVisible();
  expect(stored).toBeNull();
});

it("un refus du cœur rend l’ancien raccourci de la pastille", async () => {
  refuse = true;
  const user = userEvent.setup();
  renderSections(useShortcutsRubric, "Raccourcis");
  await waitFor(() => expect(pillButton("Écrire à Alfred")).toBeEnabled());
  await user.click(pillButton("Écrire à Alfred"));
  press({ key: "e", code: "KeyE", altKey: true });
  await waitFor(() => expect(pillSaves()).toHaveLength(1));
  await waitFor(() => expect(pillButton("Écrire à Alfred")).toHaveTextContent("⌥⇧E"));
});

it("dit chaque raccourci que le système a refusé, et le laisse réglable", async () => {
  const reason = "une autre app l’utilise peut-être";
  pill = { ...pillDefaults(), pill: status("Alt+Space", reason), meeting: status("Alt+Shift+Space", reason) };
  renderSections(useShortcutsRubric, "Raccourcis");
  expect(await screen.findByText("Le raccourci « Dicter à Alfred » n’est pas actif")).toBeVisible();
  expect(screen.getByText("Le raccourci « Répondre en réunion » n’est pas actif")).toBeVisible();
  expect(pillButton("Dicter à Alfred")).toBeEnabled();
});

it("dit que les raccourcis de la pastille n’ont pas pu être lus, garde les autres, et relit sur Réessayer", async () => {
  pill = new Error("base indisponible");
  const user = userEvent.setup();
  renderSections(useShortcutsRubric, "Raccourcis");
  expect(await screen.findByText("base indisponible")).toBeVisible();
  expect(pillButton("Dicter à Alfred")).toBeDisabled();
  expect(screen.getByRole("button", { name: /Changer le raccourci : Dicter un message/ })).toBeEnabled();
  pill = pillDefaults();
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(pillButton("Dicter à Alfred")).toBeEnabled());
  expect(screen.queryByText("base indisponible")).not.toBeInTheDocument();
});

it("la rubrique s’affiche tout de suite quand le cœur ne répond jamais", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  renderSections(useShortcutsRubric, "Raccourcis");
  expect(pillButton("Dicter à Alfred")).toBeDisabled();
  expect(screen.getByRole("button", { name: /Changer le raccourci : Dicter un message/ })).toBeEnabled();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("« Touches d’origine » remet tout, même une touche passée d’une action à l’autre ; « Annuler » rend celles d’avant", async () => {
  // Deux actions ont échangé leurs touches ; le cœur refuse une touche déjà prise.
  const swapped = {
    ...pillDefaults(),
    write: { ...status("Alt+Shift+E"), shortcut: "Alt+Shift+C" },
    live: { ...status("Alt+Shift+C"), shortcut: "Alt+Shift+E" },
  };
  pill = swapped;
  stored = { palette: "Mod+J" };
  const answered = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "pill.shortcuts.set") {
      const { id, shortcut } = args as { id: string; shortcut: string };
      const taken = Object.entries(pill).some(([other, one]) => other !== id && shortcut && one.shortcut === shortcut);
      if (taken) throw new Error("déjà prise");
    }
    return answered?.(command, args) as never;
  });
  await useShortcuts.getState().load();
  const user = userEvent.setup();
  renderSections(useShortcutsRubric, "Raccourcis");
  await waitFor(() => expect(pillButton("Écrire à Alfred")).toHaveTextContent("⌥⇧C"));
  await user.click(screen.getByRole("button", { name: "Touches d’origine" }));
  await waitFor(() => expect(pillButton("Parler en continu")).toHaveTextContent("⌥⇧C"));
  expect(pillButton("Écrire à Alfred")).toHaveTextContent("⌥⇧E");
  expect(stored).toBeNull();
  await waitFor(() => expect(screen.queryByRole("button", { name: "Touches d’origine" })).not.toBeInTheDocument());

  const [done] = useNotifications.getState().items;
  expect(done.title).toBe("Les touches d’origine sont revenues");
  act(() => done.actions?.[0]?.run() ?? done.action?.run());
  await waitFor(() => expect(pillButton("Parler en continu")).toHaveTextContent("⌥⇧E"));
  await waitFor(() => expect(pillButton("Écrire à Alfred")).toHaveTextContent("⌥⇧C"));
  expect(stored).toEqual({ palette: "Mod+J" });
});

it("les raccourcis fixes se lisent, sans bouton", () => {
  renderSections(useShortcutsRubric, "Raccourcis");
  expect(screen.getByText("Panneau de droite")).toBeVisible();
  expect(screen.queryByRole("button", { name: /Copier/ })).not.toBeInTheDocument();
});

import { renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../lib/native");

import { renderSections } from "../features/space/sections.test-helper";
import { invoke } from "../lib/native";
import { useShortcutSections } from "./ShortcutSettings";
import { isMac, shortcutOf, shortcutOwner, useShortcut, useShortcuts } from "./shortcuts";

let stored: unknown;
let refuse: boolean;

beforeEach(() => {
  stored = null;
  refuse = false;
  useShortcuts.setState({ custom: {}, loaded: false });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "settings.get") return stored as never;
    if (command === "settings.set") {
      if (refuse) throw new Error("disque plein");
      stored = (args as { value: unknown }).value;
      return null as never;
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
  expect(shortcutOwner("Mod+N", "palette", {})).toBe("Nouvelle conversation");
  expect(shortcutOwner("Mod+N", "palette", { newConversation: "Mod+J" })).toBeUndefined();
  expect(shortcutOwner("Mod+F", "palette", {})).toBe("Rechercher dans la page");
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
  renderSections(useShortcutSections, "Raccourcis");
  // `tests/setup.ts` rend Socle en macOS.
  const socleMod = { metaKey: true };
  const button = () => screen.getByRole("button", { name: /Changer le raccourci : Dictée/ });
  await user.click(button());
  press({ key: "n", code: "KeyN", ...socleMod });
  expect(await screen.findByText(/Déjà pris par « Nouvelle conversation »/)).toBeVisible();
  press({ key: "J", code: "KeyJ", shiftKey: true, ...socleMod });
  await waitFor(() => expect(stored).toEqual({ dictation: "Mod+Shift+J" }));
  await user.click(screen.getByRole("button", { name: "Rétablir le raccourci par défaut de Dictée" }));
  await waitFor(() => expect(stored).toBeNull());
});

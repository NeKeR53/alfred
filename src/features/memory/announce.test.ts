import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke, onNativeEvent } from "../../lib/native";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useWelcome } from "../../shell/welcome/store";
import { watchMemoryAnnounce } from "./announce";

let say: (payload: unknown) => void;

beforeEach(() => {
  vi.mocked(invoke).mockReset().mockResolvedValue({});
  vi.mocked(onNativeEvent).mockImplementation((name, listener) => {
    if (name === "memory:announce") say = listener;
    return () => {};
  });
  useNotifications.getState().clear();
  useWelcome.setState({ active: false });
  watchMemoryAnnounce();
});

it("dit une fois que la mémoire est activée, où elle range et comment la couper", () => {
  say({ folder: "/Users/lea/Documents/Alfred/Memoire" });
  // Pas encore noté comme dit : le cœur redemande, la notification ne se répète pas.
  say({ folder: "/Users/lea/Documents/Alfred/Memoire" });
  const { items } = useNotifications.getState();
  expect(items).toHaveLength(1);
  expect(items[0]).toMatchObject({ title: "Ma mémoire est activée", persistent: true });
  expect(items[0]?.description).toContain("/Users/lea/Documents/Alfred/Memoire");
  expect(items[0]?.description).toContain("Réglages › Mémoire");
  expect(invoke).toHaveBeenCalledWith("memory.update", { announced: true });

  items[0]?.action?.run();
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("memoire");
});

it("se tait pendant l’accueil, qui montre déjà ce réglage", () => {
  useWelcome.setState({ active: true });
  say({ folder: "/x" });
  expect(useNotifications.getState().items).toHaveLength(0);
  expect(invoke).not.toHaveBeenCalled();
});

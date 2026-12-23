import { act, screen } from "@testing-library/react";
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

import { invoke, onNativeEvent } from "../../lib/native";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { pressRowAction, renderSections } from "../space/sections.test-helper";
import { type RememberedFact, useRememberedFacts } from "./RememberedFacts";

let facts: RememberedFact[];
let answer: (command: string, args: unknown) => Promise<unknown>;
let changed: () => void;
let space = 0;

const fact = (id: string, text: string, more: Partial<RememberedFact> = {}): RememberedFact => ({
  id,
  text,
  since: "2026-12-20",
  until: null,
  old: false,
  ...more,
});

function useSections() {
  const section = useRememberedFacts();
  return section ? [section] : [];
}

beforeEach(() => {
  // Un espace par essai : la dernière valeur connue d’un essai ne sert pas au suivant.
  useShell.setState({ snapshot: { path: `/espace-${space++}` } as never });
  useNotifications.setState({ items: [], toasts: [] });
  facts = [
    fact("a", "Je travaille à Lyon"),
    fact("b", "Je travaille à Paris", { since: "2026-12-03", until: "2026-12-20", old: true }),
    fact("c", "Écrit à la main", { since: null }),
  ];
  answer = async (command, args) => {
    if (command === "memory.facts") return { facts };
    if (command === "memory.facts.forget") {
      const index = facts.findIndex((known) => known.id === (args as { id: string }).id);
      const [gone] = facts.splice(index, 1);
      return { removed: { line: gone.text, index } };
    }
    if (command === "memory.facts.restore") {
      facts.splice((args as { index: number }).index, 0, fact("a", (args as { line: string }).line));
      changed();
    }
    return null;
  };
  vi.mocked(invoke).mockImplementation((command, args) => answer(command, args) as never);
  vi.mocked(onNativeEvent).mockImplementation((name, listener) => {
    if (name === "memory:facts") changed = () => void act(() => (listener as (payload: unknown) => void)(null));
    return () => {};
  });
});

it("montre les souvenirs, l’ancien marqué avec sa date de fin", async () => {
  renderSections(useSections);
  expect(await screen.findByText("Je travaille à Lyon")).toBeInTheDocument();
  expect(screen.getByText("Ancienne")).toBeInTheDocument();
  expect(screen.getByText(/jusqu’au 20 déc\./)).toBeInTheDocument();
  expect(screen.getByText("Écrit à la main")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Tout voir/ })).toBeNull();
});

it("supprime tout de suite, et « Annuler » remet le souvenir", async () => {
  renderSections(useSections);
  await screen.findByText("Je travaille à Lyon");
  await pressRowAction(userEvent, "Je travaille à Lyon", "Supprimer");
  await vi.waitFor(() => expect(screen.queryByText("Je travaille à Lyon")).toBeNull());
  await vi.waitFor(() => expect(useNotifications.getState().items).toHaveLength(1));
  const [notice] = useNotifications.getState().items;
  expect(notice.title).toBe("Souvenir supprimé");
  expect(JSON.stringify(notice)).not.toContain("Lyon");
  notice.action?.run();
  expect(await screen.findByText("Je travaille à Lyon")).toBeInTheDocument();
});

it("remet la ligne et le dit quand la suppression échoue", async () => {
  const normal = answer;
  answer = (command, args) =>
    command === "memory.facts.forget" ? Promise.reject(new Error("disque plein")) : normal(command, args);
  renderSections(useSections);
  await screen.findByText("Je travaille à Lyon");
  await pressRowAction(userEvent, "Je travaille à Lyon", "Supprimer");
  await vi.waitFor(() => expect(useNotifications.getState().items[0]?.description).toContain("disque plein"));
  expect(await screen.findByText("Je travaille à Lyon")).toBeInTheDocument();
});

it("montre huit souvenirs, puis tous", async () => {
  facts = Array.from({ length: 400 }, (_, index) => fact(`f${index}`, `Souvenir ${index}`));
  renderSections(useSections);
  await screen.findByText("Souvenir 7");
  expect(screen.queryByText("Souvenir 8")).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Tout voir (400)" }));
  expect(await screen.findByText("Souvenir 399")).toBeInTheDocument();
});

it("ne montre rien sans souvenir", async () => {
  facts = [];
  renderSections(useSections);
  await vi.waitFor(() => expect(screen.queryByText("Ce que je retiens de vous")).toBeNull());
});

it("dit une lecture en panne, sans la prendre pour une liste vide", async () => {
  answer = () => Promise.reject(new Error("fichier illisible"));
  renderSections(useSections);
  expect(await screen.findByText("Les souvenirs n’ont pas pu être lus")).toBeInTheDocument();
  expect(screen.getByText("fichier illisible")).toBeInTheDocument();
});

it("affiche sa place quand le cœur ne répond jamais", () => {
  answer = () => new Promise(() => {});
  renderSections(useSections);
  expect(screen.getByText("Ce que je retiens de vous")).toBeInTheDocument();
});

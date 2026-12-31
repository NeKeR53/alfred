/**
 * Démarrage avec le dernier espace connu (CLAUDE.md, « Afficher d’abord ») : au lancement suivant, le menu s’affiche
 * sans attendre que le cœur rouvre l’espace. Les commandes de l’espace attendent sa réouverture, puis partent ; la
 * réponse du cœur remplace l’espace gardé.
 */
import "./support/dom";
import { act, cleanup, configure, render, screen, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { App } from "../src/App";
import { resetModules } from "../src/features/moduleStore/store";
import { useBadges } from "../src/shell/badges";
import { resetOpenViews } from "../src/shell/openViews";
import { clearPageMemory } from "../src/shell/pageMemory";
import { START_CACHE_KEY, useShell } from "../src/shell/store";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { findNavigation } from "./support/shell";

configure({ asyncUtilTimeout: 10_000 });
vi.setConfig({ testTimeout: 60_000 });

const reset = () => {
  resetModules();
  resetOpenViews();
  clearPageMemory();
  useShell.setState(useShell.getInitialState(), true);
  useBadges.setState({ counts: {} });
};

beforeEach(reset);

it("le dernier espace connu s’affiche avant la réponse du cœur, et l’espace se lit seulement une fois rouvert", async () => {
  // Premier lancement : l’espace ouvert est gardé.
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  render(<App />);
  expect(await within(await findNavigation()).findByRole("row", { name: "Suivi" })).toBeVisible();
  expect(JSON.parse(localStorage.getItem(START_CACHE_KEY) ?? "{}").snapshot?.path).toBe("/Users/lea/Maison");
  cleanup();
  reset();

  // Lancement suivant : le cœur met du temps à rouvrir l’espace.
  let reopen = () => {};
  const answer = backend.invoke.bind(backend);
  backend.calls.length = 0;
  backend.invoke = async (command, args) => {
    if (command === "space.restore") await new Promise<void>((resolve) => (reopen = resolve));
    return answer(command, args);
  };
  render(<App />);
  expect(await within(await findNavigation()).findByRole("row", { name: "Suivi" })).toBeVisible();
  await act(() => new Promise<void>((resolve) => setTimeout(resolve, 300)));
  const before = backend.calls.map((call) => call.command);
  expect(before).not.toContain("badges.list");
  expect(before).not.toContain("menuZones.list");

  // Rouvert : les lectures de l’espace partent, et le menu reste.
  act(() => reopen());
  await vi.waitFor(() => expect(backend.calls.map((call) => call.command)).toContain("badges.list"));
  expect(within(await findNavigation()).getByRole("row", { name: "Suivi" })).toBeVisible();
  expect(screen.queryByText(/aucun espace/i)).toBeNull();
});

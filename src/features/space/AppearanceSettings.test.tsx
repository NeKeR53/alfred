/**
 * Réglages › Apparence : tout s’affiche de mémoire, chaque choix s’applique tout de suite, une couleur illisible est
 * refusée, et un thème de l’utilisateur garde tous ses gestes dans l’éditeur.
 */
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { SOCLE_THEMES } from "socle-ui";
import { setLocale } from "../../i18n";
import { invoke } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { BASE_THEME, useAppearanceStore } from "../../shell/appearance";
import { useShell } from "../../shell/store";
import { useAppearanceSections } from "./AppearanceSettings";
import { renderSections } from "./sections.test-helper";
// L’éditeur se charge à l’ouverture ; ici, d’avance : l’essai porte sur ses gestes, pas sur la vitesse du poste.
import "./ThemeEditorModal";

const mine = { ...SOCLE_THEMES[0], name: "mon-atelier", label: "Mon atelier" };
/** Ce que l’utilisateur choisit dans la couleur libre : trois couleurs lisibles, puis une trop claire. */
// biome-ignore lint/plugin: couleurs d’essai du choix d’accent, pas un style de page.
const [FIRST, SECOND, LAST, PALE] = ["#224466", "#1f4e8c", "#1f3f8c", "#ffee88"];
let snapshot: Snapshot;
let calls: { command: string; args: Record<string, unknown> }[];

beforeEach(() => {
  setLocale("fr");
  calls = [];
  snapshot = { path: "/Maison", name: "Maison", accent: null, sections: [], settingsPages: [], modules: [] } as never;
  useShell.setState({ ...useShell.getInitialState(), snapshot }, true);
  useAppearanceStore.setState({
    ...useAppearanceStore.getInitialState(),
    userThemes: [],
    themesError: null,
    themesFolder: "/Alfred/themes",
  });
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    if (command === "space.updateLayout") snapshot = { ...snapshot, accent: args.accent as string | null };
    if (command === "space.updateLayout" || command === "space.snapshot" || command === "space.current")
      return snapshot as never;
    return null as never;
  });
});

const render = () => renderSections(useAppearanceSections, "Apparence");
const group = (name: string | RegExp) => within(screen.getByRole("radiogroup", { name }));
const accents = () => calls.filter((call) => call.command === "space.updateLayout").map((call) => call.args.accent);

it("le mode, le thème, les lignes et la langue se choisissent d’un clic", async () => {
  const user = userEvent.setup();
  render();
  expect(group("Clair ou sombre").getByRole("radio", { name: "Comme l’ordinateur" })).toBeChecked();
  await user.click(group("Clair ou sombre").getByRole("radio", { name: "Sombre" }));
  expect(useShell.getState().theme).toBe("dark");
  expect(calls.at(-1)).toEqual({ command: "settings.set", args: { key: "appearance.theme", value: "dark" } });

  const themes = group("Thème").getAllByRole("radio");
  expect(themes).toHaveLength(SOCLE_THEMES.length);
  await user.click(themes[1]);
  expect(useAppearanceStore.getState().themeName).toBe(SOCLE_THEMES[1].name);

  await user.click(group("Lignes").getByRole("radio", { name: "Aérées" }));
  await waitFor(() => expect(group("Lignes").getByRole("radio", { name: "Aérées" })).toBeChecked());

  await user.click(group("Langue").getByRole("radio", { name: "English" }));
  await waitFor(() => expect(useAppearanceStore.getState().locale).toBe("en"));
});

it("l’accent s’écrit par son nom, ou rend la main au thème", async () => {
  const user = userEvent.setup();
  render();
  expect(screen.getByRole("button", { name: "Thème" })).toHaveAttribute("aria-pressed", "true");
  await user.click(screen.getByRole("option", { name: "Bleu-vert" }));
  await waitFor(() => expect(useShell.getState().snapshot?.accent).toBe("teal"));
  expect(screen.getByRole("option", { name: "Bleu-vert" })).toHaveAttribute("aria-selected", "true");
  await user.click(screen.getByRole("button", { name: "Thème" }));
  await waitFor(() => expect(accents()).toEqual(["teal", null]));
});

it("une couleur libre : une seule écriture à la fois, la dernière gagne ; trop claire, elle est refusée avec sa raison", async () => {
  const view = render();
  const other = view.container.querySelector<HTMLInputElement>('input[type="color"]');
  if (!other) throw new Error("Pas de couleur libre");
  for (const value of [FIRST, SECOND, LAST]) fireEvent.input(other, { target: { value } });
  // La couleur du milieu, passée pendant la première écriture, ne s’écrit pas.
  await waitFor(() => expect(accents()).toEqual([FIRST, LAST]));
  await waitFor(() => expect(useShell.getState().snapshot?.accent).toBe(LAST));

  fireEvent.input(other, { target: { value: PALE } });
  expect(await screen.findByText("Cette couleur n’est pas assez contrastée")).toBeVisible();
  expect(accents()).toEqual([FIRST, LAST]);
  expect(other).toHaveValue(LAST);
});

it("fermer la rubrique ne perd pas la dernière couleur choisie", async () => {
  const view = render();
  const other = view.container.querySelector<HTMLInputElement>('input[type="color"]') as HTMLInputElement;
  for (const value of [FIRST, SECOND]) fireEvent.input(other, { target: { value } });
  view.unmount();
  await waitFor(() => expect(accents()).toEqual([FIRST, SECOND]));
});

it("un thème à soi s’ouvre dans l’éditeur, avec tous ses gestes ; un fichier illisible dit pourquoi", async () => {
  useAppearanceStore.setState({
    themeName: "mon-atelier",
    userThemes: [
      { file: "mon-atelier.json", theme: mine, issues: [] },
      { file: "casse.json", theme: null, issues: ["Ce n’est pas du JSON."] },
    ],
  });
  const user = userEvent.setup();
  render();
  expect(group("Thème").getByRole("radio", { name: "Mon atelier" })).toBeChecked();
  expect(screen.getByText("casse.json")).toBeVisible();
  expect(screen.getByText("Ce n’est pas du JSON.")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Modifier « Mon atelier »" }));
  const editor = await screen.findByRole("dialog", { name: "Modifier « Mon atelier »" });
  const offered = () =>
    within(editor)
      .queryAllByRole("button")
      .map((button) => button.getAttribute("aria-label") ?? button.textContent);
  expect(offered().join(" | ")).toMatch(/Importer/);
});

it("« Créer » part du thème choisi", async () => {
  const user = userEvent.setup();
  render();
  await user.click(screen.getByRole("button", { name: "Créer" }));
  expect(await screen.findByRole("dialog", { name: "Créer un thème" })).toBeVisible();
  expect(useAppearanceStore.getState().themeName).toBe(BASE_THEME);
});

it("s’affiche tout de suite quand le cœur ne répond jamais, avec le thème déjà connu", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  useAppearanceStore.setState({ userThemes: undefined, themeName: "mon-atelier", theme: mine });
  const started = performance.now();
  render();
  expect(group("Thème").getByRole("radio", { name: "Mon atelier" })).toBeChecked();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("le dossier des thèmes illisible se dit, avec « Réessayer » ; les thèmes prêts restent", async () => {
  useAppearanceStore.setState({ userThemes: undefined, themesError: "Dossier illisible" });
  render();
  expect(screen.getByText("Dossier illisible")).toBeVisible();
  expect(screen.getByRole("button", { name: "Réessayer" })).toBeVisible();
  expect(group("Thème").getAllByRole("radio")).toHaveLength(SOCLE_THEMES.length);
});

it("les agents près de l’heure : en ligne par défaut, en demi-cercle d’un clic (AP-160)", async () => {
  const user = userEvent.setup();
  render();
  expect(group("Agents près de l’heure").getByRole("radio", { name: "En ligne" })).toBeChecked();
  await user.click(group("Agents près de l’heure").getByRole("radio", { name: "En demi-cercle" }));
  expect(useAppearanceStore.getState().agentsLayout).toBe("arc");
  expect(calls.at(-1)).toEqual({ command: "settings.set", args: { key: "appearance.agentsLayout", value: "arc" } });
});

it("la durée des notifications dans la liste : une heure par défaut, une autre d’un clic (AP-176)", async () => {
  const user = userEvent.setup();
  render();
  const keep = () => group(/Notifications gardées dans la liste/);
  expect(keep().getByRole("radio", { name: "1 heure" })).toBeChecked();
  await user.click(keep().getByRole("radio", { name: "4 heures" }));
  expect(useAppearanceStore.getState().keepMinutes).toBe(240);
  expect(calls.at(-1)).toEqual({ command: "settings.set", args: { key: "notifications.keepMinutes", value: 240 } });
});

import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke, onNativeEvent } from "../../lib/native";
import { forgetLastKnown } from "../../shell/lastKnown";
import { useNotifications } from "../../shell/notifications";
import { MEMORY_CHANGED, type MemoryModel, type MemoryOverview, type MemoryPatch } from "../memory/core";
import { describeMemory } from "../memory/describe";
import { renderSections } from "../space/sections.test-helper";
import { useMemoryRubric } from "./MemorySettings";

let overview: MemoryOverview;
let model: MemoryModel;
let raw: number[];
let weeks: () => Promise<unknown>;
let calls: { command: string; args: unknown }[];
let announce: () => void;

/** Ce que ferait le cœur : l’interrupteur général, puis chaque module, noté ou pas. */
function apply(patch: MemoryPatch) {
  const settings = { ...overview.settings };
  let { general, sources } = overview;
  if (patch.general !== undefined) {
    if (patch.general && !sources.some((source) => source.noted)) settings.enabled = true;
    if (settings.enabled && !overview.settings.enabled) sources = sources.map((source) => ({ ...source, noted: true }));
    general = patch.general;
  }
  if (patch.paused !== undefined) settings.paused = patch.paused;
  if (patch.rawDays !== undefined) settings.rawDays = patch.rawDays;
  if (patch.folder !== undefined) settings.folder = patch.folder;
  const { noted } = patch;
  if (noted !== undefined) sources = sources.map((one) => (one.id === patch.module ? { ...one, noted } : one));
  overview = { ...overview, settings, general, sources };
  return overview;
}

const updates = () => calls.filter((call) => call.command === "memory.update").map((call) => call.args);

beforeEach(() => {
  forgetLastKnown();
  useNotifications.getState().clear();
  calls = [];
  raw = Array(52).fill(0);
  weeks = async () => ({ notes: Array.from({ length: 52 }, (_, week) => week), raw });
  overview = {
    settings: { enabled: true, paused: false, folder: null, modules: {}, files: [], rawDays: 90, announced: true },
    general: true,
    folder: "/Users/alex/Documents/Alfred/Memoire",
    defaultFolder: "/Users/alex/Documents/Alfred/Memoire",
    folderExists: true,
    sources: [
      { id: "reunions", name: "Réunions", mode: "herite", noted: true, active: true },
      { id: "finances", name: "Finances", mode: "herite", noted: true, active: true },
      { id: "agent", name: "Notes de l’agent", mode: "herite", noted: true, active: true },
    ],
    status: {
      indexing: false,
      consolidating: false,
      files: 412,
      indexedAt: "2026-12-23T08:00:00Z",
      consolidatedAt: "2026-12-23T08:00:00Z",
      error: null,
      semanticError: null,
      writerError: null,
    },
  };
  model = {
    mode: "auto",
    baseUrl: "",
    model: "",
    hasKey: false,
    via: "none",
    ready: false,
    host: null,
    effectiveModel: null,
    service: null,
  };
  vi.mocked(onNativeEvent).mockImplementation((event, handler) => {
    if (event === MEMORY_CHANGED) announce = () => handler(null);
    return () => {};
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    calls.push({ command, args });
    if (command === "memory.overview") return overview;
    if (command === "memory.model") return model;
    if (command === "memory.weeks") return weeks();
    if (command === "memory.update") return apply(args as MemoryPatch);
    if (command === "memory.consolidate") return { started: true };
    if (command === "memory.forget") return { removed: 2 };
    if (command === "files.reveal") return null;
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("allume la mémoire dans la barre du haut : tout est noté, et la pause apparaît", async () => {
  overview = apply({ general: false });
  overview = {
    ...overview,
    settings: { ...overview.settings, enabled: false },
    folderExists: false,
    sources: overview.sources.map((source) => ({ ...source, noted: false })),
  };
  const user = userEvent.setup();
  renderSections(useMemoryRubric);
  const main = await screen.findByRole("switch", { name: /Mémoire/ });
  expect(main).not.toBeChecked();
  expect(screen.queryByRole("button", { name: "Mettre en pause" })).toBeNull();
  expect(screen.getByRole("checkbox", { name: "Finances" })).not.toBeChecked();
  await user.click(main);
  await waitFor(() => expect(screen.getByRole("checkbox", { name: "Finances" })).toBeChecked());
  await user.click(screen.getByRole("button", { name: "Mettre en pause" }));
  expect(await screen.findByRole("button", { name: "Reprendre" })).toBeInTheDocument();
  expect(screen.getByText("En pause : rien n’est noté.")).toBeInTheDocument();
  expect(updates()).toEqual([{ general: true }, { paused: true }]);
});

it("ne note plus un module d’un clic, et le geste s’annule", async () => {
  const user = userEvent.setup();
  renderSections(useMemoryRubric);
  await user.click(await screen.findByRole("checkbox", { name: "Finances" }));
  await waitFor(() => expect(screen.getByRole("checkbox", { name: "Finances" })).not.toBeChecked());
  const said = useNotifications.getState().items.find((item) => item.title === "Alfred ne note plus Finances");
  act(() => said?.action?.run());
  await waitFor(() => expect(screen.getByRole("checkbox", { name: "Finances" })).toBeChecked());
  expect(updates()).toEqual([
    { module: "finances", noted: false },
    { module: "finances", noted: true },
  ]);
});

it("garde les textes moins longtemps : demande seulement si des textes partent", async () => {
  const user = userEvent.setup();
  renderSections(useMemoryRubric);
  const slider = await screen.findByRole("slider", { name: "Textes complets gardés" });
  await waitFor(() => expect(calls.some((call) => call.command === "memory.weeks")).toBe(true));
  slider.focus();
  await user.keyboard("{ArrowLeft}");
  await waitFor(() => expect(slider).toHaveAttribute("aria-valuetext", "6 mois"));
  await user.keyboard("{ArrowRight}");
  await waitFor(() => expect(slider).toHaveAttribute("aria-valuetext", "3 mois"));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  // Un texte complet d’il y a dix semaines : le garder un mois l’effacerait.
  raw = Array.from({ length: 52 }, (_, week) => (week === 41 ? 1 : 0));
  overview = { ...overview, status: { ...overview.status, indexedAt: "2026-12-23T09:00:00Z" } };
  const read = calls.filter((call) => call.command === "memory.weeks").length;
  await act(async () => announce());
  await waitFor(() => expect(calls.filter((call) => call.command === "memory.weeks").length).toBe(read + 1));
  slider.focus();
  await user.keyboard("{ArrowRight}");
  const question = await screen.findByRole("alertdialog");
  expect(question).toHaveTextContent("Garder les textes complets 1 mois seulement ?");
  await user.click(within(question).getByRole("button", { name: "Annuler" }));
  expect(updates()).toEqual([{ rawDays: 180 }, { rawDays: 90 }]);
  slider.focus();
  await user.keyboard("{ArrowRight}");
  await user.click(await screen.findByRole("button", { name: "Garder moins longtemps" }));
  await waitFor(() => expect(updates().at(-1)).toEqual({ rawDays: 30 }));
});

it("range tout de suite : le bouton attend la fin du travail", async () => {
  const user = userEvent.setup();
  renderSections(useMemoryRubric);
  await user.click(await screen.findByRole("button", { name: "Ranger maintenant" }));
  expect(await screen.findByRole("button", { name: "Rangement en cours…" })).toBeDisabled();
  overview = { ...overview, status: { ...overview.status, consolidating: true } };
  await act(async () => announce());
  expect(screen.getByRole("button", { name: "Rangement en cours…" })).toBeDisabled();
  overview = { ...overview, status: { ...overview.status, consolidating: false } };
  await act(async () => announce());
  expect(await screen.findByRole("button", { name: "Ranger maintenant" })).toBeEnabled();
});

it("dit un dossier injoignable à la place des barres ; le reste se règle", async () => {
  overview = {
    ...overview,
    settings: { ...overview.settings, folder: "/Volumes/Cle/Memoire" },
    folder: "/Volumes/Cle/Memoire",
    folderExists: false,
  };
  renderSections(useMemoryRubric);
  expect(await screen.findByText("Le dossier de la mémoire ne répond pas")).toBeInTheDocument();
  expect(screen.queryByRole("slider")).toBeNull();
  expect(screen.getByRole("checkbox", { name: "Finances" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "Ouvrir le dossier" })).toBeDisabled();
  expect(calls.some((call) => call.command === "memory.weeks")).toBe(false);
});

it("ne s’alarme pas du dossier d’office avant la première note ; un module secret ne se coche pas", async () => {
  overview = {
    ...overview,
    folderExists: false,
    sources: overview.sources.map((source) =>
      source.id === "finances" ? { ...source, secret: true, noted: false, active: false } : source,
    ),
  };
  renderSections(useMemoryRubric);
  expect(await screen.findByRole("checkbox", { name: "Finances" })).toBeDisabled();
  expect(screen.getByRole("checkbox", { name: "Finances" })).not.toBeChecked();
  expect(screen.getByRole("checkbox", { name: "Réunions" })).toBeEnabled();
  expect(screen.queryByText("Le dossier de la mémoire ne répond pas")).toBeNull();
});

it("des barres qui n’arrivent jamais ne retiennent rien ; en échec, elles se relisent", async () => {
  weeks = () => new Promise(() => {});
  const { unmount } = renderSections(useMemoryRubric);
  expect(await screen.findByRole("slider", { name: "Textes complets gardés" })).toBeInTheDocument();
  expect(screen.getByRole("checkbox", { name: "Finances" })).toBeChecked();
  unmount();
  weeks = async () => {
    throw new Error("Manifeste illisible");
  };
  const user = userEvent.setup();
  renderSections(useMemoryRubric);
  expect(await screen.findByText("Manifeste illisible")).toBeInTheDocument();
  weeks = async () => ({ notes: Array(52).fill(1), raw });
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  expect(await screen.findByRole("slider", { name: "Textes complets gardés" })).toBeInTheDocument();
});

it("dit une relecture en échec, garde la dernière valeur connue, puis se relit", async () => {
  const user = userEvent.setup();
  renderSections(useMemoryRubric);
  await screen.findByRole("checkbox", { name: "Finances" });
  const core = vi.mocked(invoke).getMockImplementation() as typeof invoke;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "memory.overview") throw new Error("Base occupée");
    return core(command, args);
  });
  act(() => announce());
  expect(await screen.findByText("La mémoire n’a pas pu être lue")).toBeInTheDocument();
  expect(screen.getByText("Base occupée")).toBeInTheDocument();
  expect(screen.getByRole("checkbox", { name: "Finances" })).toBeInTheDocument();
  vi.mocked(invoke).mockImplementation(core);
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.queryByText("La mémoire n’a pas pu être lue")).toBeNull());
});

it("montre le modèle qui range et ce qu’il a manqué", async () => {
  model = { ...model, via: "module", ready: true, host: "ia.example", effectiveModel: "mistral-medium" };
  overview = { ...overview, status: { ...overview.status, writerError: "Quota dépassé." } };
  renderSections(useMemoryRubric);
  expect(await screen.findByRole("button", { name: "mistral-medium" })).toBeInTheDocument();
  expect(screen.getByText(/Quota dépassé\./)).toBeInTheDocument();
});

it("range le choix du dossier sous « Avancé »", async () => {
  const user = userEvent.setup();
  renderSections(useMemoryRubric, "Mémoire", { fold: true });
  const advanced = await screen.findByRole("button", { name: "Avancé" });
  expect(screen.queryByText("/Users/alex/Documents/Alfred/Memoire")).toBeNull();
  await user.click(advanced);
  expect(await screen.findByText("/Users/alex/Documents/Alfred/Memoire")).toBeInTheDocument();
  expect(
    screen.getByText(/Aucun modèle choisi pour ranger : les synthèses sont de simples listes/),
  ).toBeInTheDocument();
});

it("résume l’état de la mémoire en une phrase", () => {
  expect(describeMemory(overview)).toBe("Activée partout.");
  expect(describeMemory(apply({ module: "finances", noted: false }))).toBe("Activée partout, sauf Finances.");
  expect(describeMemory(apply({ paused: true }))).toBe("En pause : rien n’est noté.");
  expect(describeMemory(apply({ general: false }))).toBe("Désactivée : rien n’est noté.");
});

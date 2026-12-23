/**
 * Droit de créer : le profil créateur demande le droit d’écrire dans un marketplace. Sans lui, le choix est désactivé
 * et dit pourquoi ; un droit perdu ramène au profil utilisateur, un droit revenu le rend.
 */
import "./support/dom";
import { act, configure, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, beforeEach, expect, it, vi } from "vitest";
import { App } from "../src/App";
import { type CreatorAccess, canWriteTo } from "../src/shell/creatorAccess";
import { isCreator, useShell } from "../src/shell/store";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { compileRubrics } from "./support/settings";
import { findNavigation } from "./support/shell";

beforeAll(compileRubrics, 60_000);

const refused: CreatorAccess = { allowed: false, reason: "refused", marketplaces: { equipe: "refused" } };
const unreachable: CreatorAccess = { allowed: false, reason: "unreachable", marketplaces: { equipe: "unreachable" } };
const granted: CreatorAccess = { allowed: true, reason: null, marketplaces: { equipe: "writable", public: "refused" } };

// Poste ou CI chargés : l’application entière se monte, le test attend plus longtemps.
configure({ asyncUtilTimeout: 10_000 });
vi.setConfig({ testTimeout: 60_000 });

// `native.ts` n’ouvre sa source d’événements qu’une fois : elle suit chaque nouveau faux backend du fichier.
let source: unknown;

beforeEach(() => useShell.setState({ creatorAccess: null }));

async function open(access: CreatorAccess, profile: "user" | "creator") {
  useShell.setState({ profile: null, view: { kind: "agent" } });
  const backend = new FakeBackend().install();
  backend.creatorAccess = access;
  backend.settings.set("shell.profile", profile);
  backend.withSpace("/Users/lea/Maison", "Maison", builtModules());
  const bridge = globalThis.EventSource as unknown as { instances: unknown[] };
  if (source) bridge.instances = [source];
  render(<App />);
  const navigation = await findNavigation();
  source ??= bridge.instances[0];
  await within(navigation).findByRole("row", { name: "Suivi" });
  return backend;
}

async function openProfile(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "Réglages" }));
  const settings = await screen.findByRole("dialog", { name: "Réglages" });
  await user.click(within(settings).getByRole("button", { name: "Système" }));
  return { settings, creator: await within(settings).findByRole("radio", { name: "Mes pages, et en créer" }) };
}

it("sans droit d’écrire : créer est désactivé et dit pourquoi ; le droit donné, il se choisit", async () => {
  const backend = await open(refused, "user");
  const user = userEvent.setup();
  const { settings, creator } = await openProfile(user);
  expect(creator).toBeDisabled();
  expect(within(settings).getByText("Aucune de vos sources ne vous donne le droit d’écrire.")).toBeVisible();

  backend.creatorAccess = granted;
  await user.click(within(settings).getByRole("button", { name: "Vérifier mes droits" }));
  await user.click(await within(settings).findByRole("radio", { name: "Mes pages, et en créer" }));
  expect(isCreator(useShell.getState())).toBe(true);
  expect(within(settings).queryByRole("button", { name: "Vérifier mes droits" })).not.toBeInTheDocument();
});

it("marketplaces injoignables : retour au profil utilisateur, avec la raison ; leur retour rend la création", async () => {
  const backend = await open(granted, "creator");
  expect(await screen.findByRole("row", { name: "Création" })).toBeInTheDocument();
  act(() => backend.emit("creator:access", unreachable));
  expect(await screen.findByText("Retour au profil Utilisateur")).toBeInTheDocument();
  for (const name of ["Création", "Activité"]) expect(screen.queryByRole("row", { name })).not.toBeInTheDocument();
  act(() => backend.emit("creator:access", granted));
  expect(await screen.findByRole("row", { name: "Création" })).toBeInTheDocument();
});

it("un marketplace qui ne répond jamais ne retient pas l’écran, et un refus du cœur rend le profil d’avant", async () => {
  const backend = await open({ allowed: null, reason: null, marketplaces: {} }, "user");
  const user = userEvent.setup();
  const { settings, creator } = await openProfile(user);
  expect(creator).toBeDisabled();
  expect(within(settings).getByText(/Vérification de votre droit d’écrire/)).toBeVisible();

  backend.creatorAccess = refused;
  act(() => useShell.getState().setProfile("creator"));
  await act(async () => undefined);
  expect(await screen.findByText("Le profil n’a pas été enregistré")).toBeInTheDocument();
  expect(useShell.getState().profile).toBe("user");
});

it("publier ne se propose que là où l’on a le droit d’écrire", () => {
  expect(["equipe", "public", "nouveau"].filter((id) => canWriteTo(granted, id))).toEqual(["equipe", "nouveau"]);
});

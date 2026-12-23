/**
 * Profil utilisateur : Alfred et les pages de ses modules, ni Plugins ni Activité (la création des modules).
 * Le profil se choisit dans Réglages › Système ; Créateur ajoute Création et Activité.
 */
import "./support/dom";
import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, expect, it } from "vitest";
import { App } from "../src/App";
import { render } from "../src/features/agent/socle.test-helper";
import { useShell } from "../src/shell/store";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { compileRubrics } from "./support/settings";
import { findNavigation } from "./support/shell";

beforeAll(compileRubrics, 60_000);

it("profil utilisateur : Alfred et ses pages, sans Plugins ni Activité ; Créateur, dans Système, les ajoute", async () => {
  useShell.setState({ profile: "user", view: { kind: "modules" } });
  const backend = new FakeBackend().install();
  backend.withSpace("/Users/lea/Maison", "Maison", builtModules());
  const user = userEvent.setup();
  render(<App />);

  const navigation = await findNavigation();
  await within(navigation).findByRole("row", { name: "Suivi" });
  // Création demandée : Alfred s’affiche à sa place.
  expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();
  // Alfred en tête de la section Agents, sous les pages (AP-15) ; plus d’entrée « Agent » au pied du menu.
  const agents = await screen.findByRole("treegrid", { name: "Agents" });
  expect(within(agents).getByRole("row", { name: "Alfred" })).toBeInTheDocument();
  expect(screen.queryByRole("treegrid", { name: "Navigation du bas" })).not.toBeInTheDocument();
  for (const name of ["Création", "Activité"]) expect(screen.queryByRole("row", { name })).not.toBeInTheDocument();

  await user.click(screen.getByRole("button", { name: "Réglages" }));
  const settings = await screen.findByRole("dialog", { name: "Réglages" });
  await user.click(within(settings).getByRole("button", { name: "Système" }));
  await user.click(await within(settings).findByRole("radio", { name: "Mes pages, et en créer" }));
  expect(useShell.getState().profile).toBe("creator");
  expect(
    backend.calls.some((call) => call.command === "settings.set" && JSON.stringify(call.args).includes("creator")),
  ).toBe(true);
  await user.keyboard("{Escape}");
  expect(await screen.findByRole("row", { name: "Création" })).toBeInTheDocument();
  expect(screen.getByRole("row", { name: "Activité" })).toBeInTheDocument();
});

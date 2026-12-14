/**
 * Profil utilisateur : ni l’agent Alfred, ni Plugins, ni Activité ; les pages de ses modules, et la première s’affiche.
 * Le profil se choisit dans Réglages → Général ; Créateur ramène Agent, Plugins et Activité.
 */
import "./support/dom";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { App } from "../src/App";
import { render } from "../src/features/agent/socle.test-helper";
import { useShell } from "../src/shell/store";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { findNavigation } from "./support/shell";

it("profil utilisateur : les pages de ses modules seulement ; Créateur, dans Général, ramène Agent, Plugins et Activité", async () => {
  useShell.setState({ profile: "user", view: { kind: "agent" } });
  const backend = new FakeBackend().install();
  backend.withSpace("/Users/lea/Maison", "Maison", builtModules());
  const user = userEvent.setup();
  render(<App />);

  const navigation = await findNavigation();
  const first = await within(navigation).findByRole("row", { name: "Suivi" });
  await waitFor(() => expect(first).toHaveAttribute("aria-selected", "true"));
  for (const name of ["Agent", "Plugins", "Activité"])
    expect(screen.queryByRole("row", { name })).not.toBeInTheDocument();
  expect(screen.queryByText("Que puis-je faire pour vous ?")).not.toBeInTheDocument();

  await user.click(screen.getByRole("button", { name: "Réglages" }));
  const settings = await screen.findByRole("dialog", { name: "Réglages" });
  await user.click(within(settings).getByRole("button", { name: "Général" }));
  await user.click(await within(settings).findByRole("radio", { name: /Créateur/ }));
  expect(useShell.getState().profile).toBe("creator");
  expect(
    backend.calls.some((call) => call.command === "settings.set" && JSON.stringify(call.args).includes("creator")),
  ).toBe(true);
  await user.keyboard("{Escape}");
  expect(await screen.findByRole("row", { name: "Plugins" })).toBeInTheDocument();
  expect(screen.getByRole("row", { name: "Activité" })).toBeInTheDocument();
});

/**
 * Panneau de l’agent dans l’application entière (AP-17) : fermé au premier lancement, comme dans T3 Code, il ne se
 * monte et ne lit `roster.panel` qu’à son ouverture ; l’ouverture choisie est gardée pour le lancement suivant.
 */
import "./support/dom";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { App } from "../src/App";
import { render } from "../src/features/agent/socle.test-helper";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";

it("fermé au premier lancement, monté à l’ouverture, ouverture gardée", async () => {
  localStorage.removeItem("alfred.agents.detailsOpen");
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  const user = userEvent.setup();
  render(<App />);
  expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();

  // Fermé : rien n’est monté, rien n’est lu.
  expect(screen.queryByRole("region", { name: "Identité" })).not.toBeInTheDocument();
  expect(backend.commandsCalled()).not.toContain("roster.panel");

  await user.click(screen.getByRole("button", { name: "Afficher Panneau de droite" }));
  expect(await screen.findByRole("region", { name: "Identité" })).toBeVisible();
  await waitFor(() => expect(backend.commandsCalled().filter((command) => command === "roster.panel")).toHaveLength(1));
  expect(localStorage.getItem("alfred.agents.detailsOpen")).toBe("true");
});

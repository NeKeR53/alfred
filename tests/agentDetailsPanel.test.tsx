/**
 * Suivi de l’agent dans l’application entière (AP-108) : affiché à droite au premier lancement ; fermé, il ne se monte
 * pas et ne lit pas `roster.panel`. L’ouverture choisie est gardée pour le lancement suivant.
 */
import "./support/dom";
import { cleanup, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { App } from "../src/App";
import { useAgentDetailsOpen } from "../src/features/agent/conversationViews";
import { render } from "../src/features/agent/socle.test-helper";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";

const EMPTY = /^Rien pour l.instant$/;

it("ouvert au premier lancement ; fermé, le choix est gardé et rien n’est monté ni lu", async () => {
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  const user = userEvent.setup();
  const reads = () => backend.commandsCalled().filter((command) => command === "roster.panel").length;
  render(<App />);
  expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();
  expect(await screen.findByText(EMPTY, {}, { timeout: 5_000 })).toBeVisible();
  await waitFor(() => expect(reads()).toBe(1));

  await user.click(screen.getByRole("button", { name: "Afficher Panneau de droite" }));
  await waitFor(() => expect(screen.queryByText(EMPTY)).not.toBeInTheDocument());
  expect(localStorage.getItem("alfred.agents.detailsOpen")).toBe("false");
  expect(useAgentDetailsOpen.getState().open).toBe(false);

  const before = reads();
  cleanup();
  render(<App />);
  expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();
  expect(screen.queryByText(EMPTY)).not.toBeInTheDocument();
  expect(reads()).toBe(before);
}, 30_000);

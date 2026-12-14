import { screen, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import type { ModuleSummary, Snapshot } from "../../lib/types";
import { useShell } from "../../shell/store";
import { renderSections } from "../space/sections.test-helper";
import { useActivitySections } from "./ActivitySettings";
import { automation, core, resetCore } from "./testCore";

beforeEach(() => {
  resetCore();
  useShell.setState({
    snapshot: { path: "/espace", modules: [] as ModuleSummary[] } as unknown as Snapshot,
  });
  core.automations = [
    automation({ lastRunAt: new Date().toISOString(), lastStatus: "ok" }),
    automation({
      id: "synthese",
      name: "Synthèse du matin",
      lastStatus: "error",
      lastRunAt: new Date().toISOString(),
      lastError: "La conversation n’a pas répondu en 10 minutes.",
    }),
  ];
});

it("Activité des Réglages : l’échec en tête avec son geste, puis ce qui tourne seul, sans journal ni modification", async () => {
  renderSections(useActivitySections, "Activité");
  const attention = (await screen.findByRole("heading", { name: "À regarder" })).closest("section") as HTMLElement;
  expect(await within(attention).findByText("Synthèse du matin")).toBeInTheDocument();
  expect(within(attention).getByText(/n’a pas répondu/)).toBeInTheDocument();
  const automatic = screen.getByRole("heading", { name: "Ce qui tourne seul" }).closest("section") as HTMLElement;
  expect(within(automatic).queryByText("Synthèse du matin")).not.toBeInTheDocument();
  expect(screen.getByText(/1 en échec/)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /journal/i })).not.toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: /Modifier/ })).not.toBeInTheDocument();
});

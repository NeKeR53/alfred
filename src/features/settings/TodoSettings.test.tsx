import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke, onNativeEvent } from "../../lib/native";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useShell } from "../../shell/store";
import { renderSections } from "../modules/settingsHarness";
import { type ModuleOverview, useModules } from "../modules/store";
import { useOnboarding } from "../setup/Onboarding";
import { pressRowAction } from "../space/sections.test-helper";
import { useTodoSections } from "./TodoSettings";

/** « À faire », en tête des Réglages : ce qui manque, chaque ligne avec son bouton. */
function overview(module: string, name: string, extra: Partial<ModuleOverview> = {}): ModuleOverview {
  return {
    module,
    name,
    version: "1.0.0",
    description: "",
    readOnly: false,
    hidden: false,
    origin: { kind: "marketplace", name: "Équipe", pinned: false, edited: false },
    setup: { ready: true, left: 0, total: 2 },
    update: null,
    publications: [],
    share: null,
    status: { label: "Prêt", tone: "success" },
    ...extra,
  };
}

const update = {
  blocked: null,
  pinned: false,
  sourceMissing: false,
  withdrawn: false,
  locallyModified: false,
  edited: false,
};

beforeEach(() => {
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockRejectedValue(new Error("absent du test"));
  useModules.setState({ overview: undefined, failures: {} });
  useOnboarding.setState({ module: null });
  useShell.setState({ view: { kind: "agent" } });
});

it("liste les modules à terminer, les mises à jour et les partages en échec, avec leur bouton", async () => {
  const user = userEvent.setup();
  useModules.setState({
    overview: [
      overview("jira", "Jira", { setup: { ready: false, left: 1, total: 3 } }),
      overview("gitlab", "GitLab", { update: { ...update, available: "2.4.0" } }),
      overview("crm", "CRM", { update: { ...update, available: "3.0.0", pinned: true } }),
      overview("cache", "Cache", { hidden: true, setup: { ready: false, left: 2, total: 2 } }),
      overview("notes", "Notes", {
        share: { linked: true, url: null, lastSync: null, lastError: "Dépôt injoignable", problems: [] },
      }),
    ],
  });
  renderSections(useTodoSections, "À faire");
  expect(screen.getByText("Terminer Jira")).toBeInTheDocument();
  expect(screen.getByText("1 étape sur 3 à faire.")).toBeInTheDocument();
  expect(screen.getByText("Mettre à jour GitLab")).toBeInTheDocument();
  expect(screen.getByText("Partage de Notes en échec")).toBeInTheDocument();
  // Un module figé ne propose pas sa mise à jour ; un module masqué n’attend rien.
  expect(screen.queryByText("Mettre à jour CRM")).not.toBeInTheDocument();
  expect(screen.queryByText("Terminer Cache")).not.toBeInTheDocument();

  await pressRowAction(user, "Terminer Jira", "Reprendre");
  expect(useOnboarding.getState()).toMatchObject({ module: "jira", start: "resume" });
  // Un module installé s’ouvre sur sa page des Réglages, où sa version attend.
  await pressRowAction(user, "Mettre à jour GitLab", "Voir");
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:gitlab");
});

it("rien à faire : « Tout est prêt. »", () => {
  useModules.setState({ overview: [overview("jira", "Jira")] });
  renderSections(useTodoSections, "À faire");
  expect(screen.getByText("Tout est prêt.")).toBeInTheDocument();
});

it("une lecture en échec se dit, elle ne passe pas pour « Tout est prêt »", async () => {
  useModules.setState({ overview: undefined, failures: { overview: "Espace illisible" } });
  renderSections(useTodoSections, "À faire");
  expect(await screen.findByText(/Ce qu’il reste à faire n’a pas pu être lu : Espace illisible/)).toBeInTheDocument();
  expect(screen.queryByText("Tout est prêt.")).not.toBeInTheDocument();
});

import { render, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { SettingsModal } from "../../shell/SettingsModal";
import { useShell } from "../../shell/store";
import { useModulesPage } from "../modules/page/open";
import { openMarketplaces, openModuleSettings, openSettings } from "./open";
import { settingsTabs } from "./tabs";

// Chaque rubrique affiche son seul nom : le test porte sur l’ordre et le choix de la rubrique, pas sur leur contenu.
const tabs = settingsTabs.map((tab) => ({ ...tab, useSections: undefined, render: () => <p>Rubrique {tab.label}</p> }));

beforeEach(() => {
  useShell.setState({ view: { kind: "agent" }, activeTab: {} });
});

it("range les rubriques : À faire, Général, Apparence et menu, Agent, Modèles d’IA, Voix, puis Accès", () => {
  const labels = settingsTabs.map((tab) => tab.label);
  const order = ["À faire", "Général", "Apparence et menu", "Agent", "Modèles d’IA", "Voix", "Raccourcis", "Accès"].map(
    (label) => labels.indexOf(label),
  );
  expect(order).toEqual([...order].sort((a, b) => a - b));
  expect(order).not.toContain(-1);
  expect(labels).not.toContain("Ordre du menu");
  for (const moved of ["Marketplace", "Mots de passe et clés"]) expect(labels).not.toContain(moved);
  // Extensions, en dernier : ce qui sert à utiliser Alfred, la création des modules restant sur la page Création.
  expect(labels.slice(-4)).toEqual(["Modules", "Marketplaces", "Skills", "Comptes et clés"]);
  expect(settingsTabs[0]).toMatchObject({ id: "todo" });
  for (const moved of ["Automatisations", "Scripts de l’agent", "États", "Journal"])
    expect(labels).not.toContain(moved);
});

it("s’ouvre sur « À faire » quand aucune rubrique n’est demandée", () => {
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(screen.getByText("Rubrique À faire")).toBeInTheDocument();
  expect(screen.queryByText("Rubrique Modules")).not.toBeInTheDocument();
});

it("ouvre la rubrique demandée ; les réglages d’un module ont leur page dans Réglages, le catalogue aussi", () => {
  openSettings("appearance");
  const { unmount } = render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(screen.getByText("Rubrique Apparence et menu")).toBeInTheDocument();

  openModuleSettings("crm");
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:crm");

  // Les Réglages restent ouverts, sur la rubrique Marketplaces du groupe Plugins.
  unmount();
  openMarketplaces();
  expect(useModulesPage.getState().tab).toBe("catalog");
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("plugins:catalog");
});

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

it("range les rubriques : Général, Apparence et menu, Agent, Modèles d’IA, Voix, puis Accès", () => {
  const labels = settingsTabs.map((tab) => tab.label);
  const order = ["Général", "Apparence et menu", "Agent", "Modèles d’IA", "Voix", "Raccourcis", "Accès"].map((label) =>
    labels.indexOf(label),
  );
  expect(order).toEqual([...order].sort((a, b) => a - b));
  expect(order).not.toContain(-1);
  expect(labels).not.toContain("Ordre du menu");
  for (const moved of ["Modules", "Marketplace", "Mots de passe et clés"]) expect(labels).not.toContain(moved);
  expect(settingsTabs[0]).toMatchObject({ id: "space" });
  for (const moved of ["Automatisations", "Scripts de l’agent", "États", "Journal"])
    expect(labels).not.toContain(moved);
});

it("s’ouvre sur Général quand aucune rubrique n’est demandée", () => {
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(screen.getByText("Rubrique Général")).toBeInTheDocument();
  expect(screen.queryByText("Rubrique Modules")).not.toBeInTheDocument();
});

it("ouvre la rubrique demandée ; la fiche d’un module et le catalogue s’ouvrent dans la page Modules", () => {
  openSettings("appearance");
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(screen.getByText("Rubrique Apparence et menu")).toBeInTheDocument();

  openModuleSettings("crm");
  expect(useShell.getState().view).toEqual({ kind: "modules" });
  expect(useModulesPage.getState()).toMatchObject({ tab: "installed", installed: "crm" });

  openMarketplaces();
  expect(useModulesPage.getState().tab).toBe("catalog");
});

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
const tabs = settingsTabs.map((tab) => ({
  ...tab,
  useSections: undefined,
  useRubric: undefined,
  content: undefined,
  render: () => <p>Rubrique {tab.label}</p>,
}));

beforeEach(() => {
  useShell.setState({ view: { kind: "agent" }, activeTab: {} });
});

it("range les rubriques par sujet : Bien démarrer, Vous, Cet espace de travail, Assistant, Extensions, Avancé", () => {
  const labels = settingsTabs.map((tab) => tab.label);
  expect(labels).toEqual([
    "Bien démarrer",
    "Apparence",
    "Menu de gauche",
    "Raccourcis",
    "Voix et dictée",
    "Arrière-plan",
    "Espaces de travail",
    "Sauvegardes",
    "Exporter et importer",
    "Activité",
    "Agent",
    "Conversations",
    "Modèles d’IA",
    "Mémoire",
    "Accès et confidentialité",
    "Modules",
    "Marketplaces",
    "Skills",
    "Comptes et clés",
    "Historique des réglages",
    "Source des modèles",
    "Éditeur de texte",
    "Thèmes personnels",
    "Profil créateur",
    "Diagnostic",
  ]);
  // Chaque groupe a son titre sur sa première entrée ; « Bien démarrer » est seul, en tête.
  expect(settingsTabs.filter((tab) => tab.groupTitle).map((tab) => tab.groupTitle)).toEqual([
    "Vous",
    "Cet espace de travail",
    "Assistant",
    "Extensions",
    "Avancé",
  ]);
  // Une rubrique à sections a sa tuile et sa phrase d’intro (D-675) ; Skills et Comptes sont des rubriques pleines.
  for (const tab of settingsTabs.filter((candidate) => !candidate.content)) {
    expect(tab.hue, tab.id).toBeTruthy();
    expect(tab.intro, tab.id).toBeTruthy();
  }
  expect(settingsTabs[0]).toMatchObject({ id: "start" });
  for (const moved of ["Automatisations", "Scripts de l’agent", "États", "Journal", "À faire", "Général"])
    expect(labels).not.toContain(moved);
});

it("chaque langue nomme toutes les rubriques", async () => {
  const { buildSettingsTabs } = await import("./tabs");
  const { en } = await import("../../i18n/locales/en");
  const english = buildSettingsTabs(en);
  expect(english.map((tab) => tab.id)).toEqual(settingsTabs.map((tab) => tab.id));
  expect(english[0]?.label).toBe("Get started");
});

it("s’ouvre sur « Bien démarrer » quand aucune rubrique n’est demandée", () => {
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(screen.getByText("Rubrique Bien démarrer")).toBeInTheDocument();
  expect(screen.queryByText("Rubrique Modules")).not.toBeInTheDocument();
});

it("un ancien lien mène à la rubrique qui a pris sa place", () => {
  openSettings("todo");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("start");
  openSettings("space");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("spaces");
  openSettings("modules");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("plugins:modules");
});

it("ouvre la rubrique demandée ; les réglages d’un module ont leur page dans Réglages, le catalogue aussi", () => {
  openSettings("appearance");
  const { unmount } = render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(screen.getByText("Rubrique Apparence")).toBeInTheDocument();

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

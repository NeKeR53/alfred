import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useState } from "react";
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

import type { ResolvedPage } from "../../lib/types";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { SettingsModal } from "../../shell/SettingsModal";
import { useShell } from "../../shell/store";
import type { BuiltInTab } from "../../shell/types";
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
  // Une rubrique à sections a sa tuile (D-675), sans phrase d’intro (AP-105) ; Skills et Comptes sont des rubriques pleines.
  for (const tab of settingsTabs.filter((candidate) => !candidate.content)) {
    expect(tab.hue, tab.id).toBeTruthy();
    expect(tab, tab.id).not.toHaveProperty("intro");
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

/** Deux rubriques à crochet et une pleine, longues dans le menu ; `mounts` compte les montages des crochets. */
function liveTabs(mounts: string[]): BuiltInTab[] {
  const rubric = (id: string, label: string): BuiltInTab => ({
    id,
    label,
    useSections: () => {
      const [value, setValue] = useState(false);
      useEffect(() => {
        mounts.push(id);
      }, []);
      return [
        {
          id: "commune",
          title: `Section ${label}`,
          settings: [
            { id: "ligne", type: "switch", label: `Interrupteur ${label}`, value, onChange: setValue },
            { id: "texte", type: "text", label: "Nom", value: "", validate: () => "Refusé.", onChange: () => {} },
          ],
        },
      ];
    },
  });
  return [
    rubric("un", "Premier"),
    rubric("deux", "Deuxième"),
    { id: "pleine", label: "Pleine", content: () => <p>Contenu plein</p> },
  ];
}

it("garde le menu et sa recherche d’une rubrique à l’autre ; seuls les crochets de la rubrique se remontent", async () => {
  const user = userEvent.setup();
  const mounts: string[] = [];
  render(<SettingsModal tabs={liveTabs(mounts)} pages={[]} onClose={() => {}} />);
  const menu = screen.getByRole("navigation", { name: "Rubriques des réglages" });
  menu.scrollTop = 120;
  await user.type(within(menu).getByRole("combobox"), "e");
  // Un titre n’apparaît jamais avec les sections d’une autre rubrique, à aucun changement du DOM.
  const seen = new Set<string>();
  const region = () => {
    const title = screen.queryByRole("heading", { level: 2, name: /Premier|Deuxième|Pleine/ })?.textContent;
    const section = screen.queryByRole("heading", { level: 3 })?.textContent;
    seen.add(`${title} : ${section ?? "-"}`);
  };
  const observer = new MutationObserver(region);
  observer.observe(document.body, { childList: true, subtree: true, characterData: true });
  await user.click(within(menu).getByRole("button", { name: "Deuxième" }));
  expect(await screen.findByRole("heading", { name: "Section Deuxième" })).toBeInTheDocument();
  await user.click(within(menu).getByRole("button", { name: "Pleine" }));
  expect(await screen.findByText("Contenu plein")).toBeInTheDocument();
  await user.click(within(menu).getByRole("button", { name: "Premier" }));
  await waitFor(() => expect(screen.getByRole("heading", { name: "Section Premier" })).toBeInTheDocument());
  observer.disconnect();
  expect([...seen].sort()).toEqual(["Deuxième : Section Deuxième", "Pleine : -", "Premier : Section Premier"]);
  // Le même menu, à la même place, avec sa recherche.
  expect(screen.getByRole("navigation", { name: "Rubriques des réglages" })).toBe(menu);
  expect(menu.scrollTop).toBe(120);
  expect(within(menu).getByRole("combobox")).toHaveValue("e");
  expect(mounts).toEqual(["un", "deux", "un"]);
});

it("met à jour la rubrique ouverte, et ne passe pas une saisie d’une rubrique à l’autre", async () => {
  const user = userEvent.setup();
  render(<SettingsModal tabs={liveTabs([])} pages={[]} onClose={() => {}} />);
  await user.click(screen.getByRole("switch", { name: "Interrupteur Premier" }));
  await waitFor(() => expect(screen.getByRole("switch", { name: "Interrupteur Premier" })).toBeChecked());
  await user.type(screen.getByRole("textbox", { name: "Nom" }), "brouillon");
  act(() => useShell.getState().setActiveTab(SETTINGS_SECTION, "deux"));
  expect(screen.getByRole("switch", { name: "Interrupteur Deuxième" })).not.toBeChecked();
  expect(screen.getByRole("textbox", { name: "Nom" })).toHaveValue("");
});

it("une page de module garde son icône, et sa description se lit dans le « ? » de son titre", async () => {
  const user = userEvent.setup();
  const page = (id: string, more: Partial<ResolvedPage>) =>
    ({
      reference: `caisse/${id}`,
      module: "caisse",
      id,
      title: id,
      description: "",
      missing: true,
      ...more,
    }) as ResolvedPage;
  const pages = [
    page("comptes", { title: "Comptes", icon: "wallet", description: "Compte et rythme des relevés." }),
    page("divers", { title: "Divers" }),
  ];
  render(<SettingsModal tabs={liveTabs([])} pages={pages} onClose={() => {}} />);
  const menu = screen.getByRole("navigation", { name: "Rubriques des réglages" });
  const entry = (name: string) => within(menu).getByRole("button", { name });
  expect(entry("Comptes").querySelector(".lucide-wallet")).toBeInTheDocument();
  expect(entry("Divers").querySelector(".lucide-file-text")).toBeInTheDocument();

  await user.click(entry("Comptes"));
  const header = (await screen.findByRole("heading", { level: 2, name: "Comptes" })).closest("header") as HTMLElement;
  expect(header.querySelector(".lucide-wallet")).toBeInTheDocument();
  // Pas de phrase sous le titre (D-810) : le « ? » la donne.
  expect(within(header).queryByText("Compte et rythme des relevés.")).not.toBeInTheDocument();
  expect(within(header).getByRole("button", { name: "Compte et rythme des relevés." })).toBeInTheDocument();
  await user.click(entry("Divers"));
  const plain = (await screen.findByRole("heading", { level: 2, name: "Divers" })).closest("header") as HTMLElement;
  expect(within(plain).queryByRole("button")).not.toBeInTheDocument();
});

import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useState } from "react";
import { beforeAll, beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { en } from "../../i18n/locales/en";
import { invoke, onNativeEvent } from "../../lib/native";
import type { ModuleSummary, ResolvedPage } from "../../lib/types";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { SettingsModal } from "../../shell/SettingsModal";
import { useShell } from "../../shell/store";
import type { BuiltInTab } from "../../shell/types";
import { openModules, useModulesPage } from "../modules/page/open";
import { pressRowAction } from "../space/sections.test-helper";
import { openModuleSettings, openSettings } from "./open";
import { useStartProgress } from "./startProgress";
import { buildSettingsTabs, loadModulePage, settingsTabs } from "./tabs";

// Chaque vue affiche son seul nom : le test porte sur l’ordre et le choix de la vue, pas sur leur contenu.
const named = (label: string) => async () => () => [{ id: "nom", content: <p>Vue {label}</p> }];
const tabs = settingsTabs.map((tab) => ({
  ...tab,
  load: tab.load && named(tab.label),
  tabs: tab.tabs?.map((one) => ({ ...one, load: named(one.label) })),
}));

beforeAll(async () => {
  await loadModulePage();
}, 60_000);

beforeEach(() => {
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockResolvedValue(null);
  useShell.setState({ view: { kind: "agent" }, activeTab: {}, profile: "user" });
  useStartProgress.setState({ progress: undefined, finished: false, answered: [] });
});

const menuLabels = () =>
  [...screen.getByRole("navigation").querySelectorAll<HTMLElement>("button[data-category]")].map(
    (button) => button.textContent,
  );

it("range les rubriques par sujet : Vous, Alfred, l’espace, l’ordinateur", () => {
  const groups: Record<string, string[]> = {};
  for (const tab of settingsTabs) {
    const group = tab.group ?? "";
    groups[group] = [...(groups[group] ?? []), tab.label];
  }
  expect(groups).toEqual({
    start: ["Premiers pas"],
    you: ["Apparence", "Menu", "Voix", "Raccourcis"],
    alfred: ["Agents", "Modèles", "Mémoire", "Automatisations"],
    space: ["Modules", "Skills", "Comptes", "Accès", "Sauvegardes"],
    computer: ["Espaces", "Système", "Atelier"],
  });
  // Chaque groupe a son titre sur sa première entrée ; « Premiers pas » est seul, en tête.
  expect(settingsTabs.filter((tab) => tab.groupTitle).map((tab) => tab.groupTitle)).toEqual([
    "Vous",
    "Alfred",
    "Cet espace",
    "Ordinateur",
  ]);
  // Une rubrique a une vue, ou deux onglets au moins.
  for (const tab of settingsTabs)
    expect(tab.load ? 1 : (tab.tabs?.length ?? 0), tab.id).toBeGreaterThan(tab.load ? 0 : 1);
});

it("chaque langue nomme toutes les rubriques", () => {
  const english = buildSettingsTabs(en);
  expect(english.map((tab) => tab.id)).toEqual(settingsTabs.map((tab) => tab.id));
  expect(english[0]?.label).toBe("First steps");
});

it("s’ouvre sur « Premiers pas » quand aucune rubrique n’est demandée ; finis, ils laissent la place à Apparence", async () => {
  useShell.setState({ snapshot: { path: "/maison", name: "Maison", sections: [] } as never });
  useStartProgress.setState({ progress: { space: "/maison", done: 2, total: 5 } });
  const { unmount } = render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(await screen.findByText("Vue Premiers pas")).toBeInTheDocument();
  expect(screen.queryByText("Vue Installés")).not.toBeInTheDocument();
  // L’avancée se lit dans le menu ; finie pendant la visite, l’entrée reste jusqu’à la prochaine ouverture.
  expect(menuLabels()[0]).toBe("Premiers pas2/52 étapes sur 5 faites");
  act(() => useStartProgress.setState({ progress: { space: "/maison", done: 5, total: 5 }, finished: true }));
  expect(menuLabels()[0]).toMatch(/^Premiers pas/);
  unmount();
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(await screen.findByText("Vue Apparence")).toBeInTheDocument();
  expect(menuLabels()[0]).toBe("Apparence");
});

it("l’avancée comptée dans un autre espace ne s’affiche pas", async () => {
  useShell.setState({ snapshot: { path: "/bureau", name: "Bureau", sections: [] } as never });
  useStartProgress.setState({ progress: { space: "/maison", done: 2, total: 5 } });
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  await screen.findByText("Vue Premiers pas");
  expect(menuLabels()[0]).toBe("Premiers pas");
  // Le groupe de l’espace porte le nom de l’espace ouvert.
  expect(within(screen.getByRole("navigation")).getByRole("group", { name: "Bureau" })).toBeInTheDocument();
});

it("« Atelier » n’est là que pour un créateur ; son ancien lien mène alors à Système, où le profil se choisit", async () => {
  openSettings("diagnostic");
  const { unmount } = render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(await screen.findByText("Vue Système")).toBeInTheDocument();
  expect(menuLabels()).not.toContain("Atelier");
  unmount();
  useShell.setState({ profile: "creator" });
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(await screen.findByText("Vue Atelier")).toBeInTheDocument();
});

it("chaque ancien lien mène à la vue qui a pris sa place", async () => {
  useShell.setState({ profile: "creator" });
  const moved: Record<string, string> = {
    todo: "Premiers pas",
    start: "Premiers pas",
    appearance: "Apparence",
    themes: "Apparence",
    shortcuts: "Raccourcis",
    voice: "Alfred parle",
    background: "Système",
    profile: "Système",
    agents: "Agents",
    conversations: "Répondre",
    "ai-models": "Voir, entendre, chercher",
    "model-source": "Voir, entendre, chercher",
    memory: "Mémoire",
    activity: "Automatisations",
    access: "Accès",
    transfer: "Installés",
    "plugins:modules": "Installés",
    "plugins:catalog": "Découvrir",
    "plugins:skills": "Dans cet espace",
    "plugins:accounts": "Comptes",
    backups: "Sauvegardes",
    space: "Espaces",
    spaces: "Espaces",
    history: "Atelier",
    "text-editor": "Atelier",
    diagnostic: "Atelier",
  };
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  for (const [old, view] of Object.entries(moved)) {
    act(() => openSettings(old));
    expect(await screen.findByText(`Vue ${view}`), old).toBeInTheDocument();
  }
});

it("ouvre la vue demandée ; les réglages d’un module ont leur page dans Modules, le catalogue aussi", async () => {
  openSettings("apparence");
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  expect(await screen.findByText("Vue Apparence")).toBeInTheDocument();

  openModuleSettings("crm");
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:crm");
  // Module inconnu (désinstallé) : la liste des modules, jamais une page vide.
  expect(await screen.findByText("Vue Installés")).toBeInTheDocument();

  act(() => openModules({ tab: "catalog" }));
  expect(useModulesPage.getState().tab).toBe("catalog");
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(await screen.findByText("Vue Découvrir")).toBeInTheDocument();
  expect(screen.getByRole("tab", { name: "Découvrir" })).toHaveAttribute("aria-selected", "true");
});

it("une rubrique dont le code ne se charge pas, ou qui plante, le dit à sa place ; le menu reste et « Réessayer » la rend", async () => {
  vi.spyOn(console, "warn").mockImplementation(() => {});
  vi.spyOn(console, "error").mockImplementation(() => {});
  const user = userEvent.setup();
  let missing = true;
  let broken = true;
  const faulty: BuiltInTab[] = [
    { id: "un", label: "Premier", load: named("Premier") },
    {
      id: "absente",
      label: "Absente",
      load: async () => {
        if (missing) throw new Error("fichier absent");
        return () => [{ id: "nom", content: <p>Vue Absente</p> }];
      },
    },
    {
      id: "fautive",
      label: "Fautive",
      load: async () => () => {
        if (broken) throw new Error("rendu impossible");
        return [{ id: "nom", content: <p>Vue Fautive</p> }];
      },
    },
  ];
  render(<SettingsModal tabs={faulty} pages={[]} onClose={() => {}} />);
  await screen.findByText("Vue Premier");
  await user.click(screen.getByRole("button", { name: "Absente" }));
  const retry = () => screen.findByRole("button", { name: "Réessayer" });
  await retry();
  expect(screen.getByRole("heading", { level: 1, name: "Absente" })).toBeInTheDocument();
  missing = false;
  await user.click(await retry());
  expect(await screen.findByText("Vue Absente")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Fautive" }));
  await retry();
  broken = false;
  await user.click(await retry());
  expect(await screen.findByText("Vue Fautive")).toBeInTheDocument();
});

it("la recherche trouve un réglage d’un onglet fermé, et l’ouvre", async () => {
  const user = userEvent.setup();
  render(<SettingsModal tabs={tabs} pages={[]} onClose={() => {}} />);
  await screen.findByText("Vue Premiers pas");
  await user.type(screen.getByRole("searchbox"), "hugging");
  await user.click(await screen.findByRole("button", { name: "Les modèles d’ici viennent de" }));
  expect(await screen.findByText("Vue Voir, entendre, chercher")).toBeInTheDocument();
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modeles:autres");
});

/** Deux rubriques à crochet et une pleine, longues dans le menu ; `mounts` compte les montages des crochets. */
function liveTabs(mounts: string[]): BuiltInTab[] {
  const rubric = (id: string, label: string): BuiltInTab => ({
    id,
    label,
    keywords: ["essai"],
    load: async () => () => {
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
    {
      id: "pleine",
      label: "Pleine",
      keywords: ["essai"],
      load: async () => () => ({ sections: [], content: <p>Contenu plein</p> }),
    },
  ];
}

it("garde le menu et sa recherche d’une rubrique à l’autre ; seuls les crochets de la rubrique se remontent", async () => {
  const user = userEvent.setup();
  const mounts: string[] = [];
  render(<SettingsModal tabs={liveTabs(mounts)} pages={[]} onClose={() => {}} />);
  const menu = await screen.findByRole("navigation", { name: "Rubriques des réglages" });
  menu.scrollTop = 120;
  await user.type(within(menu).getByRole("searchbox"), "essai");
  // Un titre n’apparaît jamais avec les sections d’une autre rubrique, à aucun changement du DOM.
  const seen = new Set<string>();
  const region = () => {
    const title = screen.queryByRole("heading", { level: 1 })?.textContent;
    const section = screen.queryByRole("heading", { level: 2 })?.textContent;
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
  expect(within(menu).getByRole("searchbox")).toHaveValue("essai");
  expect(mounts).toEqual(["un", "deux", "un"]);
});

it("met à jour la rubrique ouverte, et ne passe pas une saisie d’une rubrique à l’autre", async () => {
  const user = userEvent.setup();
  render(<SettingsModal tabs={liveTabs([])} pages={[]} onClose={() => {}} />);
  await user.click(await screen.findByRole("switch", { name: "Interrupteur Premier" }));
  await waitFor(() => expect(screen.getByRole("switch", { name: "Interrupteur Premier" })).toBeChecked());
  await user.type(screen.getByRole("textbox", { name: "Nom" }), "brouillon");
  act(() => useShell.getState().setActiveTab(SETTINGS_SECTION, "deux"));
  expect(await screen.findByRole("switch", { name: "Interrupteur Deuxième" })).not.toBeChecked();
  expect(screen.getByRole("textbox", { name: "Nom" })).toHaveValue("");
});

it("une page placée dans les Réglages garde son icône, et s’ouvre depuis la page de son module, avec sa description", async () => {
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
    page("comptes", { title: "Relevés", icon: "wallet", description: "Compte et rythme des relevés." }),
    page("divers", { title: "Divers" }),
    page("cachee", { title: "Cachée", hidden: true }),
  ];
  const modules = [
    { id: "caisse", name: "Caisse", clients: [], schedules: [], webhooks: [], requires: [], requiredBy: [] },
  ] as unknown as ModuleSummary[];
  useShell.setState({
    snapshot: { path: "/m", name: "M", sections: [], functions: [], modules, settingsPages: pages } as never,
  });
  openModuleSettings("caisse");
  render(<SettingsModal tabs={liveTabs([]).concat(settingsTabs)} modules={modules} pages={pages} onClose={() => {}} />);
  expect(await screen.findByText("Compte et rythme des relevés.")).toBeInTheDocument();
  expect(screen.queryByText("Cachée")).not.toBeInTheDocument();
  await pressRowAction(user, "Relevés", "Ouvrir");
  const title = await screen.findByRole("heading", { level: 1, name: "Relevés" });
  expect(title.closest("header")?.querySelector(".lucide-wallet")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Caisse" }));
  expect(await screen.findByRole("heading", { level: 1, name: "Caisse" })).toBeInTheDocument();
  // Une page sans icône prend celle d’un fichier.
  await pressRowAction(user, "Divers", "Ouvrir");
  expect(await screen.findByRole("heading", { level: 1, name: "Divers" })).toBeInTheDocument();
});

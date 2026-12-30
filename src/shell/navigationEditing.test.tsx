import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { hoverRow } from "../../tests/support/rows";
import { AppShell } from "../app/AppShell";
import { useModulesPage } from "../features/modules/page/open";
import { useNavigationSections } from "../features/navigation/NavigationSettings";
import { applyLayoutChange } from "../features/navigation/navigationEditing";
import { loadModulePage } from "../features/settings/tabs";
import { invoke, openPageWindow } from "../lib/native";
import type { ResolvedPage, ResolvedSection, Snapshot } from "../lib/types";
import { useMenuZones } from "./menuZones";
import { type FullLayout, project, SETTINGS_SECTION, setPageHidden } from "./navigationLayout";
import { useNotifications } from "./notifications";
import { useShell } from "./store";

vi.mock("../lib/native", () => ({
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
  frameBase: (base: string) => base,
  inTauri: true,
  openPageWindow: vi.fn(async () => undefined),
}));

function page(module: string, id: string, title: string, extra: Partial<ResolvedPage> = {}): ResolvedPage {
  return {
    reference: `${module}/${id}`,
    module,
    id,
    title,
    icon: null,
    description: "",
    hidden: false,
    readOnly: false,
    missing: true,
    errors: [],
    uses: {},
    panel: null,
    ...extra,
  };
}

function section(
  id: string,
  label: string,
  pages: ResolvedPage[],
  extra: Partial<ResolvedSection> = {},
): ResolvedSection {
  return { id, module: id.split("/")[0], label, icon: "list-checks", color: null, hidden: false, pages, ...extra };
}

function fixture(): Snapshot {
  return {
    path: "/espace",
    name: "Espace",
    accent: null,
    sections: [
      section("suivi/principal", "Suivi", [page("suivi", "taches", "Tâches"), page("suivi", "notes", "Notes")]),
      section("crm/principal", "Clients", [page("crm", "contacts", "Contacts", { readOnly: true })]),
      section("compta/principal", "Compta", [page("compta", "factures", "Factures")]),
    ],
    settingsPages: [],
    modules: [
      {
        id: "crm",
        name: "CRM partagé",
        version: "1.0.0",
        description: "",
        readOnly: true,
        origin: null,
        hidden: false,
        requires: [],
        requiredBy: [],
        pages: 1,
        functions: 0,
        clients: [],
        webhooks: [],
        schedules: [],
      },
    ],
    functions: [],
    bindings: {},
    problems: [],
    layout: { sections: [] },
  };
}

const mockedInvoke = vi.mocked(invoke);
/** Faux backend : il applique le `layout` reçu comme le ferait `snapshot()`. */
let backend: Snapshot;
let refuseLayout: string | null;

beforeEach(() => {
  backend = fixture();
  refuseLayout = null;
  useNotifications.setState({ items: [], toasts: [] });
  useShell.setState({ snapshot: fixture(), view: { kind: "section", id: "suivi/principal" }, activeTab: {} });
  mockedInvoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "space.updateLayout") {
      if (refuseLayout) throw new Error(refuseLayout);
      backend = project(backend, args.layout as FullLayout);
      return backend;
    }
    if (command === "space.deletePage") {
      const reference = args.reference as string;
      const found = backend.sections.flatMap((candidate) => candidate.pages).find((p) => p.reference === reference);
      if (found?.readOnly) throw new Error("Le module « crm » est installé en lecture seule.");
      backend = {
        ...backend,
        sections: backend.sections.map((s) => ({ ...s, pages: s.pages.filter((p) => p.reference !== reference) })),
      };
      return null;
    }
    if (command === "space.snapshot") return backend;
    return null;
  });
});

const lastLayoutCall = () => {
  const calls = mockedInvoke.mock.calls.filter(([command]) => command === "space.updateLayout");
  return calls.at(-1)?.[1] as { layout: FullLayout; message: string } | undefined;
};

const navigation = () => screen.getAllByRole("treegrid", { name: "Navigation principale" })[0];
const sidebarLabels = () =>
  // `hidden` : la modale des Réglages, quand elle est ouverte, cache le menu aux technologies d’assistance.
  within(screen.getAllByRole("treegrid", { name: "Navigation principale", hidden: true })[0])
    .getAllByRole("row", { hidden: true })
    .map((row) => row.getAttribute("aria-label"));
const sidebarRow = (label: string) => within(navigation()).getByRole("row", { name: label });

const loadNavigation = async () => useNavigationSections;
const renderShell = (settings = false) =>
  render(
    <AppShell
      agent={<p>Agent</p>}
      settingsTabs={settings ? [{ id: "menu", label: "Menu", load: loadNavigation }] : []}
    />,
  );

// La modale des Réglages se charge à la demande (`lazy`), et attend le code de la première vue demandée : ici, la page
// d’un module. Chargées avant les tests, leur délai ne dépend ni de la charge du poste, ni du premier test qui les
// ouvre. Sinon, tous les tests qui ouvrent les Réglages attendent ce chargement (6,6 s mesurées sur un poste chargé).
beforeAll(async () => {
  await Promise.all([import("../app/SettingsModal"), loadModulePage()]);
}, 60_000);

/** Ouvre Réglages › Menu et attend son contenu. */
async function openSettings() {
  act(() => useShell.getState().setView({ kind: "settings" }));
  await screen.findByRole("button", { name: "Voir les onglets de Suivi" });
}
/** Colonne de la rubrique Menu : « Dans le menu » ou « Masquées ». */
const column = (name: string) => within(screen.getByRole("region", { name }));

/** Ouvre le menu « … » d’une section de la navigation. */
async function openSectionMenu(user: ReturnType<typeof userEvent.setup>, label: string) {
  hoverRow(screen.getByRole("row", { name: new RegExp(`^${label}`) }));
  await user.click(screen.getByRole("button", { name: `Actions de la section ${label}` }));
  return screen.findByRole("menu");
}

/** Ouvre le « … » des actions de la page affichée, dans la barre du haut. */
async function openPageMenu(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "Plus d'actions" }));
  return screen.findByRole("menu");
}

describe("réorganisation de la navigation", () => {
  it("monte et descend une section depuis son menu, et enregistre l’ordre complet", async () => {
    const user = userEvent.setup();
    renderShell();
    const menu = await openSectionMenu(user, "Suivi");
    expect(within(menu).getByRole("menuitem", { name: "Monter" })).toHaveAttribute("aria-disabled", "true");
    await user.click(within(menu).getByRole("menuitem", { name: "Descendre" }));
    expect(sidebarLabels()).toEqual(["Clients", "Suivi", "Compta"]);
    await waitFor(() => expect(lastLayoutCall()).toBeDefined());
    expect(lastLayoutCall()).toEqual({
      layout: expect.objectContaining({ sections: ["crm/principal", "suivi/principal", "compta/principal"] }),
      message: "Déplacement de la section Suivi en position 2 du menu",
    });
    expect(screen.getByText("Section Suivi déplacée en position 2 sur 3.")).toBeInTheDocument();
  });

  it("déplace l’onglet actif vers la droite depuis les actions de la page, sans en changer", async () => {
    const user = userEvent.setup();
    renderShell();
    const menu = await openPageMenu(user);
    await user.click(within(menu).getByRole("menuitem", { name: "Déplacer l’onglet vers la droite" }));
    expect(screen.getAllByRole("tab").map((t) => t.textContent)).toEqual(["Notes", "Tâches"]);
    expect(screen.getByRole("tab", { name: "Tâches" })).toHaveAttribute("aria-selected", "true");
    await waitFor(() =>
      expect(lastLayoutCall()?.layout.tabs).toEqual({ "suivi/principal": ["suivi/notes", "suivi/taches"] }),
    );
    expect(lastLayoutCall()?.message).toBe("Déplacement de l’onglet Tâches en position 2 de la section Suivi");
  });

  it("renomme une section depuis le bouton « … »", async () => {
    const user = userEvent.setup();
    renderShell();
    const menu = await openSectionMenu(user, "Suivi");
    await user.click(within(menu).getByRole("menuitem", { name: /Renommer/ }));
    const field = await screen.findByRole("textbox", { name: /Nom/ });
    await user.clear(field);
    await user.type(field, "Projets");
    await user.click(screen.getByRole("button", { name: "Renommer" }));
    await waitFor(() => expect(sidebarLabels()).toContain("Projets"));
    await waitFor(() => expect(lastLayoutCall()?.message).toBe("Renommage de la section Suivi en Projets"));
    expect(lastLayoutCall()?.layout.overrides).toEqual({ "section:suivi/principal": { label: "Projets" } });
  });

  it("ouvre la page du module de la section dans les Réglages, et seulement s’il est connu", async () => {
    const user = userEvent.setup();
    renderShell();
    let menu = await openSectionMenu(user, "Clients");
    const items = within(menu).getAllByRole("menuitem");
    expect(items[0]).toHaveTextContent("Réglages du module…");
    await user.click(items[0]);
    expect(useShell.getState().view).toEqual({ kind: "settings" });
    expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:crm");

    // « Suivi » n’a pas de module dans l’espace : pas de fiche à ouvrir.
    act(() => useShell.getState().setView({ kind: "section", id: "suivi/principal" }));
    menu = await openSectionMenu(user, "Suivi");
    expect(within(menu).queryByRole("menuitem", { name: /Réglages du module/ })).not.toBeInTheDocument();
  });

  it("change l’icône dans une grille, avec une recherche", async () => {
    const user = userEvent.setup();
    renderShell();
    const menu = await openSectionMenu(user, "Compta");
    await user.click(within(menu).getByRole("menuitem", { name: /Changer l’icône/ }));
    const search = await screen.findByRole("combobox", { name: /icônes/ });
    fireEvent.change(search, { target: { value: "pas-une-icone-xyz" } });
    expect(await screen.findByText(/Aucune icône ne correspond/)).toBeInTheDocument();
    fireEvent.change(search, { target: { value: "wallet" } });
    fireEvent.click(await screen.findByRole("radio", { name: "wallet" }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(lastLayoutCall()?.message).toBe("Changement de l’icône de la section Compta en wallet"));
    expect(lastLayoutCall()?.layout.overrides["section:compta/principal"]).toEqual({ icon: "wallet" });
  });

  it("déplace une page vers les Réglages par les actions de la page", async () => {
    const user = userEvent.setup();
    useShell.setState({ activeTab: { "suivi/principal": "suivi/notes" } });
    renderShell();
    const menu = await openPageMenu(user);
    await user.click(within(menu).getByRole("menuitem", { name: "Déplacer vers une autre section…" }));
    const dialog = await screen.findByRole("dialog", { name: "Déplacer « Notes »" });
    await user.click(within(dialog).getByRole("button", { name: /Section/ }));
    await user.click(await screen.findByRole("option", { name: "Réglages" }));
    await user.click(within(dialog).getByRole("button", { name: "Déplacer" }));
    await waitFor(() => expect(lastLayoutCall()?.message).toBe("Déplacement de la page Notes vers les Réglages"));
    expect(lastLayoutCall()?.layout.overrides["page:suivi/notes"]).toEqual({ placement: { kind: "settings" } });
    expect(useShell.getState().snapshot?.settingsPages.map((p) => p.reference)).toEqual(["suivi/notes"]);
  });

  it("supprime une page après confirmation", async () => {
    const user = userEvent.setup();
    useShell.setState({ activeTab: { "suivi/principal": "suivi/notes" } });
    renderShell();
    const menu = await openPageMenu(user);
    await user.click(within(menu).getByRole("menuitem", { name: /Supprimer la page/ }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("Supprimer la page « Notes » ?");
    await user.click(within(dialog).getByRole("button", { name: "Supprimer" }));
    await waitFor(() => expect(mockedInvoke).toHaveBeenCalledWith("space.deletePage", { reference: "suivi/notes" }));
    await waitFor(() => expect(useShell.getState().snapshot?.sections[0].pages).toHaveLength(1));
  });

  it("range les entrées d’une section créée par un module sous son titre ; un clic ouvre sa page avec l’entrée", async () => {
    const user = userEvent.setup();
    useShell.setState({
      snapshot: { ...fixture(), createdSections: [{ module: "suivi", id: "atlas", title: "Atlas", page: "notes" }] },
    });
    renderShell();
    act(() =>
      useMenuZones.setState({
        zones: { "section:suivi/atlas": { order: "page", entries: [{ id: "lot-1", label: "Lot 1", badge: 2 }] } },
      }),
    );
    // Une section du menu est un arbre nommé par son titre (socle-ui 2.13, D-623) : l’entrée est dans celui d’Atlas.
    const atlas = await screen.findByRole("treegrid", { name: "Atlas" });
    const item = within(atlas).getByRole("row", { name: "Lot 1" });
    await user.click(item);
    expect(useShell.getState().activeEntry["suivi/notes"]).toEqual({
      id: "lot-1",
      label: "Lot 1",
      zone: "section:suivi/atlas",
    });
    expect(useShell.getState().activeTab["suivi/principal"]).toBe("suivi/notes");
  });

  it("propose de masquer une page d’un module en lecture seule, et rétablit si le backend refuse", async () => {
    const user = userEvent.setup();
    act(() => useShell.setState({ view: { kind: "section", id: "crm/principal" } }));
    renderShell();
    const menu = await openPageMenu(user);
    await user.click(within(menu).getByRole("menuitem", { name: /Supprimer la page/ }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("La page « Contacts » ne peut pas être supprimée");
    expect(dialog).toHaveTextContent("module installé « CRM partagé », en lecture seule");
    await user.click(within(dialog).getByRole("button", { name: "Annuler" }));
    expect(mockedInvoke).not.toHaveBeenCalledWith("space.deletePage", expect.anything());

    // Refus du backend (état obsolète) : la page revient et l’erreur est notifiée.
    const { deletePage } = await import("../features/navigation/navigationEditing");
    await act(async () => {
      expect(await deletePage("crm/contacts")).toBe(false);
    });
    expect(useShell.getState().snapshot?.sections[1].pages.map((p) => p.reference)).toEqual(["crm/contacts"]);
    expect(useNotifications.getState().items[0]).toMatchObject({
      tone: "error",
      title: "La page « Contacts » n’a pas été supprimée",
      description: "Le module « crm » est installé en lecture seule.",
    });
  });

  it("masque une section puis la réaffiche depuis les Réglages", async () => {
    const user = userEvent.setup();
    renderShell(true);
    const menu = await openSectionMenu(user, "Clients");
    await user.click(within(menu).getByRole("menuitem", { name: "Masquer la section" }));
    expect(sidebarLabels()).toEqual(["Suivi", "Compta"]);
    await waitFor(() => expect(lastLayoutCall()?.message).toBe("Masquage de la section Clients"));

    await openSettings();
    expect(column("Dans le menu").queryByText("Clients")).not.toBeInTheDocument();
    await user.click(column("Masquées").getByRole("button", { name: "Remettre Clients dans le menu" }));
    expect(column("Dans le menu").getByText("Clients")).toBeInTheDocument();
    expect(screen.getByText("Rien n’est masqué.")).toBeInTheDocument();
    expect(sidebarLabels()).toEqual(["Suivi", "Clients", "Compta"]);
    await waitFor(() => expect(lastLayoutCall()?.message).toBe("Réaffichage de la section Clients"));
    expect(lastLayoutCall()?.layout.overrides).toEqual({});
  });

  it("une relecture partie avant l’écriture ne réaffiche pas la page masquée ; elle est refaite ensuite", async () => {
    const stale = structuredClone(backend);
    const plain = mockedInvoke.getMockImplementation()!;
    let answerRead!: (snapshot: Snapshot) => void;
    let write!: () => void;
    let reads = 0;
    mockedInvoke.mockImplementation(async (command: string, args?: unknown) => {
      if (command === "space.snapshot" && ++reads === 1)
        return new Promise<Snapshot>((resolve) => {
          answerRead = resolve;
        });
      if (command === "space.updateLayout") await new Promise<void>((resolve) => (write = resolve));
      return plain(command, args as never);
    });
    const hidden = () => useShell.getState().snapshot?.sections[0].pages[1].hidden;

    const reading = useShell.getState().refresh();
    await waitFor(() => expect(reads).toBe(1));
    const done = applyLayoutChange((current) => setPageHidden(current, "suivi/notes", true));
    expect(hidden()).toBe(true);
    await waitFor(() => expect(write).toBeDefined());
    // La réponse en retard porte l’état d’avant le geste : elle ne s’affiche pas.
    answerRead(stale);
    await reading;
    expect(hidden()).toBe(true);
    write();
    expect(await done).toBe(true);
    expect(hidden()).toBe(true);
    // La relecture écartée est refaite, et montre ce que le cœur a écrit.
    await waitFor(() => expect(reads).toBe(2));
    expect(hidden()).toBe(true);
  });

  it("une relecture arrivée juste après l’écriture, mais partie avant, ne s’affiche pas non plus", async () => {
    const stale = structuredClone(backend);
    const plain = mockedInvoke.getMockImplementation()!;
    let answerRead: ((snapshot: Snapshot) => void) | undefined;
    mockedInvoke.mockImplementation(async (command: string, args?: unknown) =>
      command === "space.snapshot"
        ? new Promise<Snapshot>((resolve) => {
            answerRead = resolve;
          })
        : plain(command, args as never),
    );
    const reading = useShell.getState().refresh();
    await waitFor(() => expect(answerRead).toBeDefined());
    await applyLayoutChange((current) => setPageHidden(current, "suivi/notes", true));
    answerRead?.(stale);
    await reading;
    expect(useShell.getState().snapshot?.sections[0].pages[1].hidden).toBe(true);
  });

  it("les onglets se déplient sous leur ligne : l’un se masque et revient sans quitter sa place", async () => {
    const user = userEvent.setup();
    renderShell(true);
    await openSettings();
    await user.click(screen.getByRole("button", { name: "Voir les onglets de Suivi" }));
    const tabs = within(screen.getByRole("list", { name: "Onglets de « Suivi »" }));
    await user.click(tabs.getByRole("button", { name: "Masquer Notes" }));
    await waitFor(() => expect(lastLayoutCall()?.layout.overrides).toEqual({ "page:suivi/notes": { hidden: true } }));
    await user.click(tabs.getByRole("button", { name: "Remettre Notes dans le menu" }));
    await waitFor(() => expect(lastLayoutCall()?.layout.overrides).toEqual({}));
  });

  it("une page des Réglages masquée se retrouve parmi les masquées", async () => {
    const placed = fixture();
    placed.settingsPages = [page("suivi", "options", "Options", { hidden: true })];
    backend = placed;
    useShell.setState({ snapshot: placed });
    const user = userEvent.setup();
    renderShell(true);
    await openSettings();
    await user.click(column("Masquées").getByRole("button", { name: "Remettre Options dans le menu" }));
    await waitFor(() => expect(useShell.getState().snapshot?.settingsPages[0].hidden).toBe(false));
  });

  it("masque un module entier ; l’ordre du menu le dit désactivé et mène à sa fiche, sans le réactiver", async () => {
    renderShell(true);
    await openSettings();
    await act(async () => {
      // Ce que l’ordre gardé dit d’un module masqué (par un agent) : la page Réglages le montre tel.
      const overrides = { "module:crm": { hidden: true } };
      await applyLayoutChange(() => ({
        layout: { sections: [], tabs: {}, settings: [], overrides },
        message: "Masquage du module CRM partagé",
        announce: "Module CRM partagé masqué.",
      }));
    });
    expect(sidebarLabels()).toEqual(["Suivi", "Compta"]);
    await waitFor(() => expect(lastLayoutCall()?.message).toBe("Masquage du module CRM partagé"));
    expect(lastLayoutCall()?.layout.overrides).toEqual({ "module:crm": { hidden: true } });
    expect(await screen.findByText("Module CRM partagé désactivé")).toBeInTheDocument();
    await userEvent
      .setup()
      .click(column("Masquées").getByRole("button", { name: "Ouvrir la fiche du module CRM partagé" }));
    // Le module ouvre sa fiche dans le panneau de la page Création.
    expect(useShell.getState().view).toEqual({ kind: "modules" });
    expect(useModulesPage.getState().opened).toBe("crm");
    expect(lastLayoutCall()?.layout.overrides).toEqual({ "module:crm": { hidden: true } });
  });

  it("réordonne au clavier, renomme et change l’icône sur place depuis les Réglages", async () => {
    backend = project(fixture(), { sections: [], tabs: {}, settings: [], overrides: {} });
    backend.sections[1].hidden = true;
    useShell.setState({ snapshot: structuredClone(backend) });
    renderShell(true);
    await openSettings();
    const user = userEvent.setup();
    screen.getByRole("button", { name: /Déplacer Suivi/ }).focus();
    await user.keyboard(" {ArrowDown}{Enter}");
    // « Clients », masquée, garde sa place au milieu.
    await waitFor(() =>
      expect(lastLayoutCall()?.layout.sections).toEqual(["compta/principal", "crm/principal", "suivi/principal"]),
    );

    await user.click(screen.getByRole("button", { name: /Nom de Compta/ }));
    const field = screen.getByRole("textbox", { name: "Nom de Compta" });
    await user.clear(field);
    await user.type(field, "Comptes{Enter}");
    await waitFor(() => expect(lastLayoutCall()?.message).toBe("Renommage de la section Compta en Comptes"));

    await user.click(screen.getByRole("button", { name: "Changer l’icône de Comptes" }));
    fireEvent.change(await screen.findByRole("combobox", { name: /icônes/ }), { target: { value: "wallet" } });
    fireEvent.click(await screen.findByRole("radio", { name: "wallet" }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() =>
      expect(lastLayoutCall()?.layout.overrides["section:compta/principal"]).toEqual({
        label: "Comptes",
        icon: "wallet",
      }),
    );
  });

  it("sans module, le menu le dit et mène au choix d’un module", async () => {
    useShell.setState({ snapshot: { ...fixture(), sections: [] } });
    renderShell(true);
    act(() => useShell.getState().setView({ kind: "settings" }));
    await userEvent.setup().click(await screen.findByRole("button", { name: "Choisir un module" }));
    expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modules:decouvrir");
  });

  it("revient en arrière et notifie quand le backend refuse un changement", async () => {
    const user = userEvent.setup();
    refuseLayout = "Écriture impossible.";
    renderShell();
    const menu = await openSectionMenu(user, "Suivi");
    await user.click(within(menu).getByRole("menuitem", { name: "Masquer la section" }));
    await waitFor(() => expect(sidebarLabels()).toEqual(["Suivi", "Clients", "Compta"]));
    expect(useNotifications.getState().items[0]).toMatchObject({
      tone: "error",
      title: "La navigation n’a pas été modifiée",
      description: "Écriture impossible.",
    });
  });
});

describe("sections par instance", () => {
  /** Une section Jira par instance du client, et une section Mail qui attend encore la sienne. */
  function withInstances(): Snapshot {
    const copy = (instance: string, label: string) =>
      section(
        `jira/principal@${instance}`,
        `Jira — ${label}`,
        [
          page("jira", "tickets", "Tickets", { reference: `jira/tickets@${instance}`, instance }),
          page("jira", "projets", "Projets", { reference: `jira/projets@${instance}`, instance }),
        ],
        { perInstance: "jira", instance, instanceOf: "jira/principal" },
      );
    return {
      ...fixture(),
      sections: [
        section("suivi/principal", "Suivi", [page("suivi", "taches", "Tâches")]),
        copy("acme", "Acme"),
        copy("cloud", "Cloud"),
        section("mail/principal", "Mail", [page("mail", "boite", "Boîte")], {
          perInstance: "mail",
          waiting: "Le client « Mail » n’a encore aucune instance.",
        }),
      ],
    };
  }

  beforeEach(() => {
    backend = withInstances();
    useShell.setState({ snapshot: withInstances(), view: { kind: "section", id: "suivi/principal" }, activeTab: {} });
  });

  it("montre une entrée par instance, et une section en attente qui mène à la fiche du module", () => {
    renderShell();
    expect(sidebarLabels()).toEqual(["Suivi", "Jira — Acme", "Jira — Cloud", "Mail"]);
    act(() => useShell.getState().setView({ kind: "section", id: "mail/principal" }));
    expect(screen.getByText("En attente d’un compte")).toBeInTheDocument();
    expect(screen.getByText("Le client « Mail » n’a encore aucune instance.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Ajouter un compte" }));
    // La page du module Mail s’ouvre dans les Réglages : ses comptes s’y règlent.
    expect(useShell.getState().view).toEqual({ kind: "settings" });
    expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:mail");
  });

  it("sans compte, montre les pages communes d’une section et fait attendre seulement ses pages par compte", () => {
    const waiting = withInstances();
    waiting.sections[3] = section(
      "mail/principal",
      "Mail",
      [
        page("mail", "accueil", "Accueil", { perInstance: null }),
        page("mail", "boite", "Boîte", { perInstance: "mail" }),
      ],
      { waiting: "Le client « Mail » n’a encore aucune instance." },
    );
    useShell.setState({ snapshot: waiting });
    renderShell();
    act(() => useShell.getState().setView({ kind: "section", id: "mail/principal" }));
    expect(screen.queryByText("En attente d’un compte")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("tab", { name: "Boîte" }));
    expect(screen.getByText("En attente d’un compte")).toBeInTheDocument();
  });

  it("montre les comptes d’une section en onglets dans une seule entrée, et ouvre l’onglet du compte nommé", () => {
    const tabs = withInstances();
    tabs.sections.push(
      section(
        "prefect/principal",
        "Prefect",
        [
          page("prefect", "deploiements", "Prod", { reference: "prefect/deploiements@prod", instance: "prod" }),
          page("prefect", "deploiements", "Recette", {
            reference: "prefect/deploiements@recette",
            instance: "recette",
          }),
        ],
        { perInstance: "prefect", instancesAs: "tabs" },
      ),
    );
    useShell.setState({ snapshot: tabs });
    renderShell();
    expect(sidebarLabels()).toEqual(["Suivi", "Jira — Acme", "Jira — Cloud", "Mail", "Prefect"]);
    act(() => useShell.getState().setView({ kind: "section", id: "prefect/principal" }));
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual(["Prod", "Recette"]);
    useShell.getState().openPage("prefect/deploiements@recette");
    expect(useShell.getState().view).toEqual({ kind: "section", id: "prefect/principal" });
    expect(useShell.getState().activeTab["prefect/principal"]).toBe("prefect/deploiements@recette");
    useShell.getState().openPage("prefect/deploiements");
    expect(useShell.getState().activeTab["prefect/principal"]).toBe("prefect/deploiements@prod");
  });

  it("ouvre la page déclarée dans la première copie, ou celle de l’instance nommée", () => {
    useShell.getState().openPage("jira/tickets");
    expect(useShell.getState().view).toEqual({ kind: "section", id: "jira/principal@acme" });
    expect(useShell.getState().activeTab["jira/principal@acme"]).toBe("jira/tickets@acme");
    useShell.getState().openPage("jira/tickets@cloud");
    expect(useShell.getState().view).toEqual({ kind: "section", id: "jira/principal@cloud" });
  });

  it("applique aux copies ce qui est réglé pour la section déclarée, sauf ce que chacune règle elle-même", () => {
    const projected = project(withInstances(), {
      sections: ["mail/principal", "jira/principal", "suivi/principal"],
      tabs: {},
      settings: [],
      overrides: {
        "section:jira/principal": { hidden: true },
        "section:jira/principal@cloud": { label: "Mon cloud" },
      },
    });
    expect(projected.sections.map((s) => [s.label, s.hidden])).toEqual([
      ["Mail", false],
      ["Jira — Acme", true],
      ["Mon cloud", true],
      ["Suivi", false],
    ]);
  });

  it("déplace la page d’une copie vers une autre section, jamais dans les Réglages", async () => {
    const user = userEvent.setup();
    useShell.setState({ view: { kind: "section", id: "jira/principal@acme" } });
    renderShell();
    const menu = await openPageMenu(user);
    expect(within(menu).getByRole("menuitem", { name: /Masquer l’onglet/ })).toBeInTheDocument();
    // Ouvrir la copie seule dans sa fenêtre garde sa référence.
    await user.click(within(menu).getByRole("menuitem", { name: /Ouvrir dans une nouvelle fenêtre/ }));
    expect(vi.mocked(openPageWindow)).toHaveBeenCalledWith("jira/tickets@acme");
    await user.click(await openPageMenu(user).then((m) => within(m).getByRole("menuitem", { name: /Déplacer vers/ })));
    const dialog = await screen.findByRole("dialog", { name: "Déplacer « Tickets »" });
    await user.click(within(dialog).getByRole("button", { name: /Section/ }));
    expect(screen.queryByRole("option", { name: "Réglages" })).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Suivi" })).toBeInTheDocument();
  });
});

describe("page hors du menu", () => {
  const withOverrides = (overrides: FullLayout["overrides"]) => {
    const next = project(fixture(), { sections: [], tabs: {}, settings: [], overrides });
    backend = next;
    useShell.setState({ snapshot: next, view: { kind: "agent" }, activeTab: {} });
  };

  it("s’ouvre par un lien sans entrer au menu, puis s’y affiche depuis le « … » de la page", async () => {
    const user = userEvent.setup();
    withOverrides({ "section:suivi/principal": { hidden: true } });
    renderShell();
    expect(sidebarLabels()).toEqual(["Clients", "Compta"]);
    act(() => useShell.getState().openPage("suivi/notes"));
    // Ouverte avec ses onglets, comme depuis le menu, qui ne change pas.
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual(["Tâches", "Notes"]);
    expect(screen.getByRole("tab", { name: "Notes" })).toHaveAttribute("aria-selected", "true");
    expect(sidebarLabels()).toEqual(["Clients", "Compta"]);
    const menu = await openPageMenu(user);
    await user.click(within(menu).getByRole("menuitem", { name: "Afficher dans le menu" }));
    expect(sidebarLabels()).toEqual(["Suivi", "Clients", "Compta"]);
    await waitFor(() => expect(lastLayoutCall()?.layout.overrides).toEqual({}));
    expect(within(await openPageMenu(user)).queryByRole("menuitem", { name: "Afficher dans le menu" })).toBeNull();
  });

  it("d’un module masqué : ses onglets s’affichent, et l’afficher ne ramène pas les autres pages du module", async () => {
    const user = userEvent.setup();
    const base = fixture();
    base.sections.push(section("suivi/archives", "Archives", [page("suivi", "vieux", "Vieux")]));
    backend = project(base, { sections: [], tabs: {}, settings: [], overrides: { "module:suivi": { hidden: true } } });
    useShell.setState({ snapshot: backend, view: { kind: "agent" }, activeTab: {} });
    renderShell();
    act(() => useShell.getState().openPage("suivi/taches"));
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual(["Tâches", "Notes"]);
    const menu = await openPageMenu(user);
    await user.click(within(menu).getByRole("menuitem", { name: "Afficher dans le menu" }));
    expect(sidebarLabels()).toEqual(["Suivi", "Clients", "Compta"]);
    await waitFor(() =>
      expect(lastLayoutCall()?.layout.overrides).toEqual({ "section:suivi/archives": { hidden: true } }),
    );
  });

  it("onglet masqué : ouvert, il se ferme ; masqué pendant qu’il est affiché, son voisin prend la place", async () => {
    const user = userEvent.setup();
    withOverrides({ "page:suivi/notes": { hidden: true } });
    useShell.setState({ view: { kind: "section", id: "suivi/principal" } });
    renderShell();
    expect(screen.queryByRole("tab", { name: "Notes" })).toBeNull();
    act(() => useShell.getState().openPage("suivi/notes"));
    expect(screen.getByRole("tab", { name: /Notes/ })).toHaveAttribute("aria-selected", "true");
    const menu = await openPageMenu(user);
    await user.click(within(menu).getByRole("menuitem", { name: "Afficher dans le menu" }));
    await waitFor(() => expect(lastLayoutCall()?.layout.overrides).toEqual({}));
    await user.click(within(await openPageMenu(user)).getByRole("menuitem", { name: /Masquer l’onglet/ }));
    expect(useShell.getState().activeTab["suivi/principal"]).toBe("suivi/taches");
    expect(screen.queryByRole("tab", { name: /Notes/ })).toBeNull();
  });

  it("une copie ne suit plus la section déclarée quand celle-ci a sa propre entrée", () => {
    const base = fixture();
    base.sections.push(section("compta/principal@bis", "Compta Bis", [], { instanceOf: "compta/principal" }));
    const overrides = { "section:compta/principal": { hidden: true } };
    const projected = project(base, { sections: [], tabs: {}, settings: [], overrides });
    expect(projected.sections.filter((s) => s.module === "compta").map((s) => s.hidden)).toEqual([true, false]);
  });
});

describe("logo d’un service comme icône d’une entrée du menu", () => {
  const LOGO = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciLz4=";
  const withLogo = (extra: Partial<ResolvedSection> = {}): Snapshot => {
    const snapshot = fixture();
    snapshot.sections[2] = {
      ...snapshot.sections[2],
      label: "Jira",
      icon: "icons/principal.svg",
      iconUrl: LOGO,
      ...extra,
    };
    return snapshot;
  };
  const entryIcon = (label: string) => {
    const entry = sidebarRow(label);
    return {
      image: entry.querySelector("img[data-icon-image]"),
      lucide: entry.querySelector("svg.lucide:not(.lucide-ellipsis)"),
    };
  };

  it("affiche le logo dans le menu, et revient à une icône Lucide depuis « Changer l’icône… »", async () => {
    const user = userEvent.setup();
    backend = withLogo();
    useShell.setState({ snapshot: withLogo() });
    renderShell();
    const { image, lucide } = entryIcon("Jira");
    expect(image).toHaveAttribute("src", LOGO);
    expect(image).toHaveAttribute("width", "16");
    expect(lucide).toBeNull();

    await user.click(within(await openSectionMenu(user, "Jira")).getByRole("menuitem", { name: /Changer l’icône/ }));
    // « Par défaut », choisi d’office, montre le logo et le garde : rien n’est enregistré.
    const byDefault = screen.getByRole("radio", { name: "Par défaut" });
    expect(byDefault).toBeChecked();
    expect(byDefault.closest("label")?.querySelector("img[data-icon-image]")).not.toBeNull();
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    expect(lastLayoutCall()).toBeUndefined();

    await user.click(within(await openSectionMenu(user, "Jira")).getByRole("menuitem", { name: /Changer l’icône/ }));
    fireEvent.click(screen.getByRole("radio", { name: "bug" }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(lastLayoutCall()?.message).toBe("Changement de l’icône de la section Jira en bug"));
    expect(lastLayoutCall()?.layout.overrides["section:compta/principal"]).toEqual({ icon: "bug" });
    expect(entryIcon("Jira").image).toBeNull();
    expect(entryIcon("Jira").lucide).toHaveClass("lucide-bug");
  });

  it("retombe sur l’icône par défaut quand l’image manque ou ne se lit pas", () => {
    useShell.setState({ snapshot: withLogo({ iconUrl: null }) });
    const { unmount } = renderShell();
    expect(entryIcon("Jira").image).toBeNull();
    expect(entryIcon("Jira").lucide).toHaveClass("lucide-square");
    unmount();

    useShell.setState({ snapshot: withLogo() });
    renderShell();
    const image = entryIcon("Jira").image as HTMLImageElement;
    fireEvent.error(image);
    expect(entryIcon("Jira").image).toBeNull();
    expect(entryIcon("Jira").lucide).toHaveClass("lucide-square");
  });
});

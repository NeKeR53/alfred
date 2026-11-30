import { act, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "../../lib/native";
import type { ModuleSummary, Snapshot } from "../../lib/types";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { OnboardingHost, useOnboarding } from "../setup/Onboarding";
import type { CatalogModule, Marketplace, ModulePublication, ModuleUpdate, PublishInfo, UpdatePlan } from "./api";
import { useMarketplaceSections } from "./MarketplaceSettings";
import { useModulesSections, useModuleUpdates } from "./ModulesSettings";
import { renderSections } from "./settingsHarness";
import { useModuleUpdatesStore } from "./useModuleUpdates";

vi.hoisted(() => {
  // La coquille lit le thème du système dès son chargement, et jsdom n’a pas `matchMedia`.
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

vi.mock("../../lib/native", () => ({
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
}));

// jsdom ne sait pas ouvrir une modale native : l’attribut `open` suffit à ce que les tests la voient.
HTMLDialogElement.prototype.showModal = function showModal() {
  this.open = true;
};
HTMLDialogElement.prototype.close = function close() {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const noChanges = { pagesAdded: [], pagesRemoved: [], functionsAdded: [], functionsRemoved: [], newAccesses: [] };

function module(summary: Partial<ModuleSummary> & { id: string; name: string }): ModuleSummary {
  return {
    version: "0.1.0",
    description: "",
    readOnly: false,
    origin: null,
    hidden: false,
    requires: [],
    requiredBy: [],
    pages: 1,
    functions: 0,
    clients: [],
    webhooks: [],
    schedules: [],
    ...summary,
  };
}

/** Faux backend : l’état d’un poste avec un module installé en retard d’une version et un module local. */
function desk() {
  const source = "git@exemple.fr:equipe/modules.git";
  const state = {
    marketplaces: [
      {
        id: "equipe",
        url: source,
        name: "Équipe",
        addedAt: "2026-11-01T08:00:00Z",
        lastChecked: "2026-11-12T08:00:00Z",
      },
    ] as Marketplace[],
    modules: [
      module({
        id: "suivi",
        name: "Suivi",
        version: "1.0.0",
        readOnly: true,
        origin: { marketplace: source, version: "1.0.0", commit: "abc" },
        pages: 1,
        functions: 1,
      }),
      module({ id: "notes", name: "Notes" }),
    ],
    updates: [
      {
        module: "suivi",
        name: "Suivi",
        current: "1.0.0",
        available: "1.1.0",
        pinned: false,
        sourceMissing: false,
        withdrawn: false,
        marketplace: "equipe",
        marketplaceName: "Équipe",
        source,
        notes: "Ajout de la page Détails et du CRM.",
        changes: {
          ...noChanges,
          pagesAdded: ["Détails"],
          newAccesses: [{ kind: "client", id: "crm", label: "CRM de l’équipe" }],
        },
        dependencies: [],
        blocked: null,
        locallyModified: true,
        edited: false,
      },
    ] as ModuleUpdate[],
    catalog: [
      { id: "suivi", name: "Suivi", version: "1.1.0", pages: [], functions: [], installed: "1.0.0", conflict: false },
      {
        id: "facturation",
        name: "Facturation",
        version: "2.0.0",
        description: "Factures et relances",
        pages: [{ id: "factures", title: "Factures", description: "" }],
        functions: [{ id: "relancer", description: "Relance les impayés", tool: true }],
        clients: [{ id: "banque", label: "Banque" }],
        tools: [{ id: "relancer", description: "Relance les impayés" }],
        webhooks: [{ id: "paiement", description: "Paiement reçu", function: "encaisser" }],
        schedules: [{ id: "rappel", description: "Rappel des échéances", function: "relancer", everyMinutes: 60 }],
        installed: null,
        conflict: false,
        notes: "",
      },
    ] as CatalogModule[],
    publications: [] as ModulePublication[],
    /** Plan de « Tout mettre à jour ». */
    plan: null as UpdatePlan | null,
    /** Tant qu’elle n’est pas résolue, une mise à jour reste en cours. */
    updateGate: null as Promise<void> | null,
    /** Réponse de `marketplace.suggestVersion`. */
    suggestion: {
      module: "notes",
      name: "Notes",
      version: "0.1.0",
      published: null,
      local: "0.1.0",
      notes: "",
      changedFiles: null,
      modified: true,
      publishedHere: false,
      requires: [],
    } as PublishInfo,
    publishAttempts: 0,
    addAttempts: 0,
  };

  const snapshot = (): Snapshot => ({
    path: "/espace",
    name: "Démo",
    accent: null,
    sections: [],
    settingsPages: [],
    modules: state.modules,
    functions: [],
    bindings: {},
    problems: [],
  });

  const backend = async (command: string, args: Record<string, unknown> = {}): Promise<unknown> => {
    switch (command) {
      case "space.snapshot":
        return snapshot();
      case "marketplace.list":
        return state.marketplaces;
      case "marketplace.updates":
        return state.updates;
      case "marketplace.modules":
        return state.catalog;
      case "marketplace.publications":
        return state.publications;
      case "marketplace.updatePlan":
        return state.plan;
      case "marketplace.update": {
        if (state.updateGate) await state.updateGate;
        state.modules = state.modules.map((candidate) =>
          candidate.id === args.module && candidate.origin
            ? { ...candidate, version: "1.1.0", origin: { ...candidate.origin, version: "1.1.0" } }
            : candidate,
        );
        state.updates = state.updates.map((update) => ({
          ...update,
          current: "1.1.0",
          available: null,
          changes: noChanges,
          dependencies: [],
          blocked: null,
          locallyModified: false,
          edited: false,
        }));
        return { from: "1.0.0", to: "1.1.0" };
      }
      case "marketplace.pin":
        state.updates = state.updates.map((update) => ({ ...update, pinned: args.pinned as boolean }));
        state.modules = state.modules.map((candidate) =>
          candidate.id === args.module && candidate.origin
            ? { ...candidate, origin: { ...candidate.origin, pinned: args.pinned as boolean } }
            : candidate,
        );
        return null;
      case "marketplace.allowEdits":
        state.updates = state.updates.map((update) => ({ ...update, edited: true }));
        state.modules = state.modules.map((candidate) =>
          candidate.id === args.module && candidate.origin
            ? { ...candidate, readOnly: false, origin: { ...candidate.origin, edited: true } }
            : candidate,
        );
        return null;
      case "marketplace.detach":
        state.updates = [];
        state.modules = state.modules.map((candidate) =>
          candidate.id === args.module && candidate.origin
            ? { ...candidate, readOnly: false, origin: { ...candidate.origin, detached: true } }
            : candidate,
        );
        return null;
      case "marketplace.uninstall":
        state.modules = state.modules.filter((candidate) => candidate.id !== args.module);
        return null;
      case "marketplace.suggestVersion":
        return state.suggestion;
      case "marketplace.publish":
        state.publishAttempts += 1;
        if (state.publishAttempts === 1) {
          throw Object.assign(new Error("Publication bloquée : 1 problème à corriger avant de partager ce module."), {
            detail: {
              problems: [{ file: "functions/exporter.ts", line: 4, message: "Jeton écrit en clair après « Bearer »." }],
            },
          });
        }
        state.publications = [
          {
            module: args.module as string,
            marketplace: "equipe",
            marketplaceName: "Équipe",
            source,
            version: args.version as string,
            modified: false,
          },
        ];
        return { version: args.version, commit: "def" };
      case "marketplace.add": {
        state.addAttempts += 1;
        if (state.addAttempts === 1) {
          throw new Error(
            "Accès refusé (clonage). Les identifiants git configurés sur ce poste ne donnent pas accès à ce dépôt.",
          );
        }
        const added = { id: "commun", url: args.url as string, name: "commun", addedAt: "", lastChecked: null };
        state.marketplaces = [...state.marketplaces, added];
        return added;
      }
      case "marketplace.remove":
        state.marketplaces = state.marketplaces.filter((marketplace) => marketplace.id !== args.id);
        return null;
      case "marketplace.install":
        state.modules = [
          ...state.modules,
          module({ id: "facturation", name: "Facturation", version: "2.0.0", readOnly: true }),
        ];
        state.catalog = state.catalog.map((entry) =>
          entry.id === args.module ? { ...entry, installed: "2.0.0" } : entry,
        );
        return null;
      case "modules.setup":
        // Parcours de configuration : un service par besoin, aucun encore configuré.
        return {
          modules: state.modules.map((candidate) => ({
            module: candidate.id,
            name: candidate.name,
            description: candidate.description,
            welcome: "",
            installed: candidate.readOnly,
            ready: candidate.clients.length === 0,
            steps: candidate.clients.map((need) => ({
              key: `${candidate.id}/${need.id}`,
              module: candidate.id,
              moduleName: candidate.name,
              need: need.id,
              label: need.label,
              help: "",
              optional: false,
              hasTemplate: false,
              client: null,
              state: "missing",
            })),
          })),
        };
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  };

  vi.mocked(invoke).mockImplementation(backend as typeof invoke);
  useShell.setState({ snapshot: snapshot() });
  return state;
}

type User = ReturnType<typeof userEvent.setup>;

const moduleList = () => screen.getByRole("region", { name: "Modules installés" });
/** Ligne de réglage d’une section (module, offre du catalogue, marketplace). */
const rowOf = (list: HTMLElement, name: string) =>
  within(list).getByText(name, { selector: "span" }).closest("[data-setting]") as HTMLElement;
/** Noms des modules affichés, dans l’ordre. */
const namesIn = (list: HTMLElement) =>
  [...list.querySelectorAll("[data-setting]")]
    .filter((row) => row.getAttribute("data-setting") !== "attention")
    .map((row) => row.querySelector("[id$='-label'] span")?.textContent);
const lastNotification = () => useNotifications.getState().items[0]?.title;

/** Ouvre le menu « … » d’une ligne et choisit une entrée. */
async function openRowMenu(user: User, name: string, action: RegExp | string) {
  const actions = screen.getByRole("group", { name: `Actions sur ${name}` });
  // Une action à icône reste sur la ligne ; les autres sont dans « … ».
  const direct = within(actions).queryByRole("button", { name: action });
  if (direct) {
    await user.click(direct);
    return;
  }
  await user.click(within(actions).getByRole("button", { name: "Plus d'actions" }));
  await user.click(await screen.findByRole("menuitem", { name: action }));
}

const renderModules = () => renderSections(useModulesSections, "Modules");
const renderMarketplace = () => renderSections(useMarketplaceSections, "Marketplace");

beforeEach(() => {
  useModuleUpdatesStore.setState({ updates: [], checking: false });
  useNotifications.getState().clear();
});

describe("useModulesSections", () => {
  it("signale une mise à jour, en montre le détail, puis l’applique sur accord", async () => {
    const user = userEvent.setup();
    desk();
    renderModules();

    expect(await within(moduleList()).findByText("Mise à jour v1.1.0")).toBeInTheDocument();
    const row = rowOf(moduleList(), "Suivi");
    expect(within(row).getByText("Modifié sur place")).toBeInTheDocument();
    expect(within(row).getByText(/^Équipe(?: ·|$)/)).toBeInTheDocument();
    expect(within(rowOf(moduleList(), "Notes")).getByText(/^Local(?: ·|$)/)).toBeInTheDocument();
    // L’ouverture de l’écran interroge les marketplaces distants.
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("marketplace.updates", { refresh: true }));
    expect(screen.getByRole("button", { name: "Tout mettre à jour (1)" })).toBeInTheDocument();

    await openRowMenu(user, "Suivi", "Mettre à jour Suivi");
    const dialog = await screen.findByRole("dialog", { name: "Mettre à jour Suivi" });
    expect(within(dialog).getByText(/Version 1\.0\.0 → 1\.1\.0, depuis Équipe/)).toBeInTheDocument();
    expect(within(dialog).getByText("Ajout de la page Détails et du CRM.")).toBeInTheDocument();
    expect(within(dialog).getByText("Détails")).toBeInTheDocument();
    expect(within(dialog).getByText("Cette version demande de nouveaux accès")).toBeInTheDocument();
    expect(within(dialog).getByText("Client : CRM de l’équipe")).toBeInTheDocument();
    // Modifié sur place : ses changements ne partent que sur « Remplacer mes changements ».
    expect(within(dialog).getByText("Ce module est modifié sur place")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Garder ma version" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(invoke).not.toHaveBeenCalledWith("marketplace.update", expect.anything());
    expect(screen.getByText("Mise à jour v1.1.0")).toBeInTheDocument();

    await openRowMenu(user, "Suivi", "Mettre à jour Suivi");
    const again = await screen.findByRole("dialog", { name: "Mettre à jour Suivi" });
    await user.click(within(again).getByRole("button", { name: "Remplacer mes changements" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    // La version vue part avec la demande : une autre arrivée entre-temps la refuse.
    expect(invoke).toHaveBeenCalledWith("marketplace.update", {
      module: "suivi",
      replaceChanges: true,
      version: "1.1.0",
      refresh: true,
    });
    await waitFor(() => expect(screen.queryByText(/Mise à jour v/)).not.toBeInTheDocument());
    expect(screen.queryByRole("button", { name: /Tout mettre à jour/ })).not.toBeInTheDocument();
    expect(lastNotification()).toBe("Suivi mis à jour");
  });

  it("« Tout mettre à jour » montre le plan, l’avancement, puis un résultat par module dans la même fenêtre", async () => {
    const user = userEvent.setup();
    const state = desk();
    state.updates = state.updates.map((update) => ({ ...update, locallyModified: false }));
    state.plan = {
      update: [
        {
          module: "suivi",
          name: "Suivi",
          from: "1.0.0",
          to: "1.1.0",
          dependencies: [{ module: "crm", name: "CRM", action: "update", version: "1.2.0" }],
          notes: "",
          marketplaceName: "Équipe",
        },
      ],
      kept: [
        { module: "agenda", name: "Agenda", from: "2.0.0", to: "2.1.0", files: ["pages/semaine.tsx"], edited: true },
      ],
      blocked: [
        { module: "banque", name: "Banque", from: "1.0.0", to: "2.0.0", reason: "« Devis » demande Banque v1." },
      ],
      pinned: [{ module: "notes", name: "Notes", from: "0.1.0", to: "0.2.0" }],
      unreachable: [],
    };
    let finish: () => void = () => undefined;
    state.updateGate = new Promise<void>((resolve) => {
      finish = () => resolve();
    });
    renderModules();
    await user.click(await screen.findByRole("button", { name: "Tout mettre à jour (1)" }));
    const dialog = await screen.findByRole("dialog", { name: "Tout mettre à jour" });
    await within(dialog).findByText("Suivi v1.0.0 → v1.1.0");
    expect(within(dialog).getByText("Avec CRM v1.2.0")).toBeInTheDocument();
    expect(within(dialog).getByText("pages/semaine.tsx")).toBeInTheDocument();
    expect(within(dialog).getByText("« Devis » demande Banque v1.")).toBeInTheDocument();
    expect(within(dialog).getByText("Notes v0.1.0 (v0.2.0 disponible)")).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("marketplace.update", expect.anything());

    await user.click(within(dialog).getByRole("button", { name: "Mettre à jour 1 module" }));
    // En cours : la ligne le dit, l’avancement s’affiche, la fenêtre ne se ferme pas.
    expect(await within(dialog).findByText("En cours")).toBeInTheDocument();
    expect(within(dialog).getByRole("progressbar", { name: "Modules traités" })).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("marketplace.update", {
      module: "suivi",
      replaceChanges: false,
      version: "1.1.0",
      refresh: false,
    });
    finish();
    expect(await within(dialog).findByText("Terminé")).toBeInTheDocument();
    expect(within(dialog).getByText("1 module mis à jour.")).toBeInTheDocument();
    const close = within(dialog)
      .getAllByRole("button", { name: "Fermer" })
      .find((button) => button.textContent === "Fermer");
    await user.click(close as HTMLElement);
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("propose à la publication les notes du CHANGELOG.md et montre les fichiers changés", async () => {
    const user = userEvent.setup();
    const state = desk();
    state.suggestion = {
      ...state.suggestion,
      version: "0.1.1",
      published: "0.1.0",
      notes: "Export en CSV.",
      changedFiles: ["functions/exporter.ts", "pages/liste.tsx"],
      publishedHere: true,
    };
    renderModules();
    await within(moduleList()).findByText("Notes");
    await openRowMenu(user, "Notes", /Publier/);
    const dialog = await screen.findByRole("dialog", { name: "Publier Notes" });
    expect(await within(dialog).findByDisplayValue("0.1.1")).toBeInTheDocument();
    expect(within(dialog).getByLabelText(/^Notes de version/)).toHaveValue("Export en CSV.");
    const files = within(dialog).getByRole("list", { name: "Fichiers changés depuis la dernière publication" });
    expect(within(files).getByText("functions/exporter.ts")).toBeInTheDocument();
    expect(within(dialog).getByText("Fichiers changés depuis la v0.1.0 · 2")).toBeInTheDocument();
  });

  it("fige, détache après confirmation, et demande le sort des données à la suppression", async () => {
    const user = userEvent.setup();
    desk();
    renderModules();
    await screen.findByText("Mise à jour v1.1.0");

    await openRowMenu(user, "Suivi", /Figer sur cette version/);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("marketplace.pin", { module: "suivi", pinned: true }));
    expect(await within(rowOf(moduleList(), "Suivi")).findByText("Figé")).toBeInTheDocument();
    // Figé : la mise à jour reste signalée, mais ne compte plus pour « Tout mettre à jour ».
    expect(screen.getByText("Mise à jour v1.1.0")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole("button", { name: /Tout mettre à jour/ })).not.toBeInTheDocument());

    await openRowMenu(user, "Suivi", /Détacher/);
    const confirmation = await screen.findByRole("alertdialog");
    expect(within(confirmation).getByText(/ne recevra plus aucune mise à jour/)).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("marketplace.detach", expect.anything());
    await user.click(within(confirmation).getByRole("button", { name: "Détacher" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("marketplace.detach", { module: "suivi" }));
    expect(await within(rowOf(moduleList(), "Suivi")).findByText(/^Détaché(?: ·|$)/)).toBeInTheDocument();

    await openRowMenu(user, "Notes", /^Supprimer/);
    const removal = await screen.findByRole("dialog", { name: "Supprimer Notes" });
    expect(within(removal).getByRole("radio", { name: /Garder les données/ })).toBeChecked();
    await user.click(within(removal).getByRole("radio", { name: /Supprimer les données/ }));
    await user.click(within(removal).getByRole("button", { name: "Supprimer" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("marketplace.uninstall", { module: "notes", deleteData: true }),
    );
    await waitFor(() => expect(within(moduleList()).queryByText("Notes")).not.toBeInTheDocument());
  });

  it("rend un module importé modifiable sur place, après confirmation, en le gardant lié", async () => {
    const user = userEvent.setup();
    desk();
    renderModules();
    await screen.findByText("Mise à jour v1.1.0");

    // Refus : rien ne change.
    await openRowMenu(user, "Suivi", /Modifier sur place/);
    const refused = await screen.findByRole("alertdialog");
    expect(within(refused).getByText(/rien n’est écrasé sans votre accord/)).toBeInTheDocument();
    expect(within(refused).getByText(/reste lié à Équipe/)).toBeInTheDocument();
    await user.click(within(refused).getByRole("button", { name: "Annuler" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(invoke).not.toHaveBeenCalledWith("marketplace.allowEdits", expect.anything());

    // Accord : modifiable, toujours importé d’Équipe, et publiable en version supérieure.
    await openRowMenu(user, "Suivi", /Modifier sur place/);
    const accepted = await screen.findByRole("alertdialog");
    await user.click(within(accepted).getByRole("button", { name: "Modifier sur place" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("marketplace.allowEdits", { module: "suivi" }));
    expect(lastNotification()).toBe("Suivi modifiable");
    expect(within(rowOf(moduleList(), "Suivi")).getByText(/^Équipe(?: ·|$)/)).toBeInTheDocument();
    const actions = screen.getByRole("group", { name: "Actions sur Suivi" });
    await user.click(within(actions).getByRole("button", { name: "Plus d'actions" }));
    expect(await screen.findByRole("menuitem", { name: "Publier…" })).toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: /Modifier sur place/ })).not.toBeInTheDocument();
  });

  it("publie un module local et liste les problèmes quand la vérification échoue", async () => {
    const user = userEvent.setup();
    desk();
    renderModules();
    await waitFor(() =>
      expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "marketplace.list")).toBe(true),
    );
    await within(moduleList()).findByText("Notes");
    await openRowMenu(user, "Notes", /Publier/);
    const dialog = await screen.findByRole("dialog", { name: "Publier Notes" });
    // La version est proposée par le backend pour le marketplace cible.
    expect(await within(dialog).findByDisplayValue("0.1.0")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("marketplace.suggestVersion", {
      module: "notes",
      marketplace: "equipe",
      refresh: true,
    });
    expect(within(dialog).getByRole("button", { name: /Marketplace de destination/ })).toHaveTextContent("Équipe");
    await user.type(within(dialog).getByLabelText(/^Notes de version/), "Première version");

    await user.click(within(dialog).getByRole("button", { name: "Publier" }));
    const problems = await within(dialog).findByRole("list", { name: "Problèmes à corriger" });
    expect(within(dialog).getByText(/Publication bloquée : 1 problème/)).toBeInTheDocument();
    expect(within(problems).getByText("functions/exporter.ts:4")).toBeInTheDocument();
    expect(within(problems).getByText(/Jeton écrit en clair/)).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "Publier" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    const publications = vi.mocked(invoke).mock.calls.filter(([command]) => command === "marketplace.publish");
    expect(publications).toEqual(
      Array(2).fill([
        "marketplace.publish",
        { module: "notes", marketplace: "equipe", version: "0.1.0", notes: "Première version" },
      ]),
    );
    expect(lastNotification()).toBe("Notes v0.1.0 publié");
    // L’espace de travail se souvient de la publication : le module reste le sien, publié.
    expect(await within(rowOf(moduleList(), "Notes")).findByText(/^Local, publié(?: ·|$)/)).toBeInTheDocument();
  });

  it("importe depuis le Marketplace : catalogue de tous les marketplaces, fiche du module, puis configuration", async () => {
    const user = userEvent.setup();
    const state = desk();
    state.catalog.push({
      id: "notes",
      name: "Notes",
      version: "0.2.0",
      pages: [],
      functions: [],
      installed: null,
      conflict: false,
      own: { version: "0.2.0", local: "0.2.1" },
    });
    const { unmount } = renderMarketplace();
    const catalog = await screen.findByRole("region", { name: "Modules disponibles" });
    await within(catalog).findByText("Facturation");
    expect(within(rowOf(catalog, "Facturation")).getByText(/Factures et relances/)).toBeInTheDocument();
    expect(within(rowOf(catalog, "Suivi")).getByText("Installé (v1.0.0)")).toBeInTheDocument();
    expect(within(rowOf(catalog, "Suivi")).queryByRole("button", { name: /^Importer/ })).not.toBeInTheDocument();
    // Un module publié depuis cet espace de travail est le sien : ni conflit, ni import.
    expect(within(rowOf(catalog, "Notes")).getByText("Votre module")).toBeInTheDocument();
    expect(within(rowOf(catalog, "Notes")).queryByRole("button", { name: /^Importer/ })).not.toBeInTheDocument();

    // La fiche dit ce que fait le module avant de l’importer.
    await openRowMenu(user, "Facturation", "Voir Facturation");
    expect(await screen.findByRole("heading", { name: "Facturation" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Services nécessaires" })).toBeInTheDocument();
    expect(screen.getByText("Banque")).toBeInTheDocument();
    expect(screen.getByText("relancer")).toBeInTheDocument();
    expect(screen.getByText("Paiement reçu")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Importer" }));
    const dialog = await screen.findByRole("dialog", { name: "Importer Facturation v2.0.0" });
    for (const access of [
      "Client : Banque",
      "Fonction proposée aux agents : Relance les impayés",
      "Webhook : Paiement reçu",
      "Planification : Rappel des échéances (toutes les 60 min)",
    ]) {
      expect(within(dialog).getByText(access)).toBeInTheDocument();
    }
    await user.click(within(dialog).getByRole("button", { name: "Importer" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("marketplace.install", {
        marketplace: "equipe",
        module: "facturation",
        version: "2.0.0",
      }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    // Juste après l’import : Alfred mène aux modules installés et ouvre l’onboarding du module, à sa présentation.
    expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modules");
    expect(useOnboarding.getState()).toEqual({ module: "facturation", start: "intro" });
    unmount();
    renderSections(useModulesSections, "Modules", <OnboardingHost />);
    expect(await screen.findByRole("dialog", { name: "Configurer Facturation" })).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "Commencer" })).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: /Terminer plus tard/ })[0]);
    expect(useOnboarding.getState().module).toBeNull();
    expect(await within(moduleList()).findByText("Facturation")).toBeInTheDocument();
  });

  it("les marketplaces branchés se gèrent depuis le Marketplace", async () => {
    const user = userEvent.setup();
    desk();
    renderMarketplace();
    await user.click(await screen.findByRole("button", { name: "Marketplaces branchés (1)" }));
    expect(await screen.findByLabelText("Adresse git du marketplace")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Modules disponibles" }));
    expect(await screen.findByRole("region", { name: "Modules disponibles" })).toBeInTheDocument();
  });

  it("signale une nouvelle version majeure bloquée par un module qui demande l’ancienne", async () => {
    const state = desk();
    state.updates = state.updates.map((update) => ({
      ...update,
      available: "2.0.0",
      blocked: "Suivi v2.0.0 est une nouvelle version majeure : « Devis » demande « suivi » v1.0.0 ou plus (v1.x).",
    }));
    renderModules();
    expect(await within(moduleList()).findByText("v2.0.0 bloquée")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Tout mettre à jour/ })).not.toBeInTheDocument();
  });

  it("cherche et filtre les modules, puis ouvre la fiche de l’un d’eux", async () => {
    const user = userEvent.setup();
    const state = desk();
    for (const index of [1, 2, 3, 4, 5]) state.modules.push(module({ id: `m${index}`, name: `Outil ${index}` }));
    state.modules.push(module({ id: "agenda", name: "Agenda", description: "Rendez-vous de l’équipe" }));
    const page = (id: string, title: string) => ({
      reference: `suivi/${id}`,
      module: "suivi",
      id,
      title,
      icon: null,
      description: "",
      hidden: false,
      readOnly: true,
      missing: false,
      errors: [],
      uses: {},
      panel: null,
    });
    useShell.setState({
      snapshot: {
        ...(useShell.getState().snapshot as Snapshot),
        modules: state.modules,
        sections: [
          {
            id: "suivi/principal",
            module: "suivi",
            label: "Suivi",
            icon: null,
            color: null,
            hidden: false,
            pages: [page("taches", "Tâches")],
          },
        ],
      },
    });
    renderModules();
    expect(await screen.findByText("Mise à jour v1.1.0")).toBeInTheDocument();

    // La recherche ignore les accents et lit aussi la description.
    const search = screen.getByRole("combobox", { name: "Rechercher dans les modules" });
    await user.type(search, "equipe");
    await waitFor(() => expect(namesIn(moduleList())).toEqual(["Agenda"]));
    await user.clear(search);
    await user.keyboard("{Escape}");
    await waitFor(() => expect(namesIn(moduleList()).length).toBeGreaterThan(1));

    // Le filtre ne garde que les modules qui ont une mise à jour.
    await user.click(screen.getByRole("button", { name: /Afficher/ }));
    await user.click(await screen.findByRole("option", { name: "Mises à jour (1)" }));
    expect(namesIn(moduleList())).toEqual(["Suivi"]);

    // La fiche s’ouvre dans la rubrique, et le retour ramène à la liste.
    await user.click(within(moduleList()).getByRole("button", { name: "Ouvrir la fiche de Suivi" }));
    expect(screen.getByRole("heading", { name: "Suivi" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Pages" })).toBeInTheDocument();
    // La page du menu, avec son onglet.
    const entry = await screen.findByRole("region", { name: "Page Suivi" });
    expect(within(entry).getByText("Tâches")).toBeInTheDocument();
    // Rien de vide : ni comptes, ni fonctions pour un module qui n’en a pas.
    expect(screen.queryByRole("heading", { name: /Comptes/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: /fonctions/i })).not.toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Modules installés" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Tous les modules" }));
    expect(moduleList()).toBeInTheDocument();
  });
});

describe("Marketplaces branchés", () => {
  async function openSources(user: User) {
    renderMarketplace();
    await user.click(await screen.findByRole("button", { name: /^Marketplaces branchés/ }));
    return screen.findByRole("region", { name: "Marketplaces branchés" });
  }

  it("ajoute un marketplace pour tous les espaces de travail, puis le retire", async () => {
    const user = userEvent.setup();
    desk();
    const marketplaces = await openSources(user);
    await waitFor(() =>
      expect(
        within(rowOf(marketplaces, "Équipe")).getByText(/1 module importé dans cet espace de travail/),
      ).toBeInTheDocument(),
    );

    // Accès refusé : le message du backend s’affiche sous le champ, rien n’est ajouté.
    const address = screen.getByLabelText("Adresse git du marketplace");
    await user.type(address, "git@exemple.fr:commun.git");
    await user.click(screen.getByRole("button", { name: "Ajouter" }));
    expect(await screen.findByText(/Accès refusé \(clonage\)/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Ajouter" }));
    expect(await within(marketplaces).findByText("commun")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("marketplace.add", { url: "git@exemple.fr:commun.git" });
    expect(address).toHaveValue("");

    await openRowMenu(user, "Équipe", "Retirer Équipe");
    const confirmation = await screen.findByRole("alertdialog");
    expect(within(confirmation).getByText(/retiré pour tous vos espaces de travail/)).toBeInTheDocument();
    expect(within(confirmation).getByText(/1 module importé dans cet espace de travail reste/)).toBeInTheDocument();
    await user.click(within(confirmation).getByRole("button", { name: "Retirer" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("marketplace.remove", { id: "equipe" }));
    await waitFor(() => expect(within(marketplaces).queryByText("Équipe")).not.toBeInTheDocument());
  });

  it("dit la cause d’un rafraîchissement échoué et garde le message de git replié", async () => {
    const user = userEvent.setup();
    const state = desk();
    state.marketplaces[0] = {
      ...state.marketplaces[0],
      error: "Le certificat de github.com n’est pas reconnu (rafraîchissement).",
      errorDetail: "fatal: unable to access 'https://***@github.com/x/': SSL certificate problem",
    };
    const marketplaces = await openSources(user);
    const row = await waitFor(() => rowOf(marketplaces, "Équipe"));
    expect(within(row).getByText(/Le certificat de github\.com n’est pas reconnu/)).toBeInTheDocument();
    const output = within(marketplaces).getByRole("button", { name: /Message de git/ });
    expect(output).toHaveAttribute("aria-expanded", "false");
    await user.click(output);
    expect(await within(marketplaces).findByText(/SSL certificate problem/)).toBeInTheDocument();
  });
});

describe("useModuleUpdates", () => {
  it("vérifie à l’ouverture puis toutes les 30 minutes, sans compter les modules figés", async () => {
    vi.useFakeTimers();
    try {
      const state = desk();
      const checks = () =>
        vi
          .mocked(invoke)
          .mock.calls.filter(([command, args]) => command === "marketplace.updates" && args?.refresh === true).length;
      const { result, unmount } = renderHook(() => useModuleUpdates());
      await act(() => vi.advanceTimersByTimeAsync(0));
      expect(checks()).toBe(1);
      expect(result.current).toBe(1);

      state.updates = state.updates.map((update) => ({ ...update, pinned: true }));
      await act(() => vi.advanceTimersByTimeAsync(29 * 60 * 1000));
      expect(checks()).toBe(1);
      await act(() => vi.advanceTimersByTimeAsync(60 * 1000));
      expect(checks()).toBe(2);
      expect(result.current).toBe(0);

      unmount();
      await act(() => vi.advanceTimersByTimeAsync(60 * 60 * 1000));
      expect(checks()).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });
});

import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
// Le magasin de la coquille lit le thème du système à son chargement ; jsdom n’a pas `matchMedia`.
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke, onNativeEvent } from "../../lib/native";
import type { Commit, Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useWorkshopRubric } from "../settings/rubrics/workshop";
import { type Grant, useSpacesRubric } from "./SpaceSettings";
import { pressRowAction, renderSections } from "./sections.test-helper";

const renderGeneral = () => renderSections(useSpacesRubric, "Espaces");
const renderHistory = () => renderSections(useWorkshopRubric, "Atelier");

// jsdom n’implémente pas les modales natives.
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const ATELIER = "/Users/test/Espaces de travail/Atelier";
const PERSO = "/Users/test/Espaces de travail/Perso";
const PRO = "/Users/test/Espaces de travail/Pro";

let snapshot: Snapshot;
let history: Commit[];
let grants: Grant[];
let undoError: string | undefined;
let calls: Array<{ command: string; args: Record<string, unknown> }>;

const page = (reference: string, title: string) => ({
  reference,
  module: reference.split("/")[0],
  id: reference.split("/")[1],
  title,
  icon: null,
  description: "",
  hidden: false,
  readOnly: false,
  missing: false,
  errors: [],
  uses: {},
  panel: null,
});

beforeEach(() => {
  calls = [];
  undoError = undefined;
  useNotifications.getState().clear();
  useShell.setState({ recentSpaces: [] });
  snapshot = {
    path: "/Users/test/Espaces de travail/Atelier",
    name: "Atelier",
    accent: null,
    sections: [
      {
        id: "ventes/main",
        module: "ventes",
        label: "Ventes",
        icon: null,
        color: null,
        hidden: false,
        pages: [page("ventes/tableau", "Tableau des ventes")],
      },
    ],
    settingsPages: [],
    modules: [
      {
        id: "ventes",
        name: "Ventes",
        version: "1.0.0",
        description: "",
        readOnly: false,
        origin: null,
        hidden: false,
        requires: [],
        requiredBy: [],
        pages: 1,
        functions: 1,
        clients: [{ id: "jira", label: "Jira de l’équipe" }],
        webhooks: [],
        schedules: [],
      },
    ],
    functions: [],
    bindings: {},
    problems: [],
  };
  history = [
    { id: "c2", message: "Ajout de la page Tableau des ventes", date: "2026-11-12T10:00:00+01:00", files: ["a", "b"] },
    { id: "c1", message: "Création de l’espace de travail", date: "2026-11-10T09:00:00+01:00", files: ["space.json"] },
  ];
  grants = [{ subject: "page:ventes/tableau", resource: "client:jira", grantedAt: "2026-11-11T08:00:00Z" }];
  useShell.setState({
    snapshot,
    theme: "light",
    themeFollowsSystem: true,
    info: { version: "0.1.0", serverPort: 1, pageBase: "", platform: "macos", home: null },
  });
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    switch (command) {
      case "space.history":
        return history;
      case "grants.list":
        return grants;
      case "grants.revoke":
        grants = [];
        return null;
      case "space.updateLayout": {
        const input = args as { name?: string; accent?: string | null };
        snapshot = {
          ...snapshot,
          ...(input.name ? { name: input.name } : {}),
          ...("accent" in input ? { accent: input.accent ?? null } : {}),
        };
        return snapshot;
      }
      case "space.snapshot":
        return snapshot;
      case "space.open":
        snapshot = { ...snapshot, path: String(args.path), name: String(args.path).split("/").pop() ?? "" };
        return snapshot;
      case "spaces.rename":
        if (args.path === snapshot.path) snapshot = { ...snapshot, name: String(args.name) };
        return { name: args.name };
      case "spaces.trash":
      case "jobs.list":
        return command === "jobs.list" ? [] : null;
      case "space.restoreFile":
        if (undoError) throw new Error(undoError);
        return null;
      case "backups.list":
        return [];
      case "backups.settings":
        return { keep: 14 };
      case "files.reveal":
      case "settings.set":
      case "space.close":
        return null;
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  });
});

const lastCall = (command: string) => calls.filter((call) => call.command === command).at(-1)?.args;
const notifications = () => useNotifications.getState().items.map((item) => item.title);

it("un dossier par espace : l’ouvert d’abord, avec ses modules ; son nom se change sur place", async () => {
  const user = userEvent.setup();
  useShell.setState({
    recentSpaces: [
      { path: PERSO, name: "Perso", openedAt: "2026-11-13T09:00:00Z" },
      { path: ATELIER, name: "Atelier", openedAt: "2026-11-14T09:00:00Z" },
    ],
  });
  renderGeneral();
  const cards = within(screen.getByRole("list", { name: "Vos espaces" }));
  expect(
    cards.getAllByRole("button", { name: /, Ouvert$|^Ouvrir (Atelier|Perso)$/ }).map((one) => one.ariaLabel),
  ).toEqual(["Atelier, Ouvert", "Ouvrir Perso"]);
  expect(cards.getByRole("img", { name: "Contient Ventes" })).toBeInTheDocument();
  // Le dossier où il est rangé, jamais son chemin.
  expect(cards.getAllByText("Espaces de travail")).toHaveLength(2);
  expect(screen.queryByText(ATELIER)).not.toBeInTheDocument();
  // L’espace ouvert se ferme ; il ne se supprime pas sous les pieds.
  expect(cards.queryByRole("button", { name: "Supprimer « Atelier »" })).not.toBeInTheDocument();

  await user.click(cards.getByText("Atelier"));
  const field = await cards.findByRole("textbox", { name: /Nom/ });
  await user.clear(field);
  await user.type(field, "Atelier Lyon{Enter}");
  await waitFor(() => expect(lastCall("spaces.rename")).toEqual({ path: ATELIER, name: "Atelier Lyon" }));
  await waitFor(() => expect(useShell.getState().snapshot?.name).toBe("Atelier Lyon"));

  await user.click(cards.getByRole("button", { name: "Voir le dossier de « Atelier Lyon »" }));
  await waitFor(() => expect(lastCall("files.reveal")).toEqual({ path: ATELIER }));

  await user.click(cards.getByRole("button", { name: "Ouvrir Perso" }));
  await waitFor(() => expect(lastCall("space.open")).toEqual({ path: PERSO, existing: true }));
  expect(useShell.getState().recentSpaces[0]?.path).toBe(PERSO);

  // Rien ne tourne : l’espace se ferme d’un clic, rien n’est effacé.
  await user.click(await cards.findByRole("button", { name: "Fermer « Perso »" }));
  await waitFor(() => expect(useShell.getState().snapshot).toBeNull());
  expect(lastCall("space.close")).toEqual({});
});

it("un nom refusé garde la saisie ouverte", async () => {
  const user = userEvent.setup();
  renderGeneral();
  const answer = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "spaces.rename") throw new Error("Le dossier est protégé");
    return answer?.(command, args);
  });
  await user.click(screen.getByText("Atelier"));
  const field = await screen.findByRole("textbox", { name: /Nom/ });
  await user.clear(field);
  await user.type(field, "Lyon{Enter}");
  await waitFor(() => expect(useNotifications.getState().items[0]?.description).toBe("Le dossier est protégé"));
  expect(screen.getByRole("textbox", { name: /Nom/ })).toHaveValue("Lyon");
  expect(useShell.getState().snapshot?.name).toBe("Atelier");
});

it("aucun espace connu : la page dit ce qu’est un espace, et ses boutons restent", () => {
  useShell.setState({ snapshot: null, recentSpaces: [] });
  renderGeneral();
  expect(screen.getByText("Un espace est un dossier. Il garde vos modules et leurs données.")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Nouvel espace" })).toBeEnabled();
});

it("ne règle plus aucun modèle d’IA : ils ont leur rubrique, Modèles d’IA", async () => {
  renderGeneral();
  expect(await screen.findByRole("list", { name: "Vos espaces" })).toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "Modèles locaux" })).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Changer la source des modèles…" })).not.toBeInTheDocument();
  expect(calls.some((call) => /^(semantic|ocr|decisions|vision|models)\./.test(call.command))).toBe(false);
});

it("remet les réglages d’avant un commit de l’utilisateur, sans commit", async () => {
  const user = userEvent.setup();
  renderHistory();

  expect(await screen.findByText("Ajout de la page Tableau des ventes")).toBeInTheDocument();
  // Lecture seule du git de l’utilisateur, sur le seul fichier des réglages.
  expect(lastCall("space.history")).toEqual({ limit: 50, path: "alfred.json" });

  // Le commit qui a créé le fichier : rien d’avant à remettre, l’erreur du backend est rapportée telle quelle.
  undoError = "« alfred.json » n’existait pas avant ce commit : il n’y a pas d’ancien contenu à remettre.";
  await pressRowAction(user, "Création de l’espace de travail", "Revenir avant");
  let dialog = await screen.findByRole("alertdialog");
  expect(within(dialog).getByText(/Rien n’est commité/)).toBeInTheDocument();
  await user.click(within(dialog).getByRole("button", { name: "Revenir à cette version" }));
  await waitFor(() => expect(notifications()).toContain("Les réglages d’avant n’ont pas été remis"));
  expect(useNotifications.getState().items[0].description).toBe(undoError);

  undoError = undefined;
  await pressRowAction(user, "Ajout de la page Tableau des ventes", "Revenir avant");
  dialog = await screen.findByRole("alertdialog");
  await user.click(within(dialog).getByRole("button", { name: "Revenir à cette version" }));
  await waitFor(() => expect(notifications()).toContain("Réglages d’avant remis"));
  expect(lastCall("space.restoreFile")).toEqual({ commit: "c2", path: "alfred.json" });
  expect(calls.some((call) => call.command === "space.undo" || call.command === "space.commit")).toBe(false);
});

/** Ouvre « Supprimer… » d’un espace de la liste et renvoie la confirmation. */
async function askRemoval(user: ReturnType<typeof userEvent.setup>, name: string) {
  await user.click(screen.getByRole("button", { name: `Supprimer « ${name} »` }));
  return screen.findByRole("alertdialog");
}
it("supprime un autre espace de la liste sans toucher au disque, ou le met à la corbeille si on le coche", async () => {
  useShell.setState({
    recentSpaces: [
      { path: ATELIER, name: "Atelier", openedAt: "2026-11-16T09:00:00Z" },
      { path: PERSO, name: "Perso", openedAt: "2026-11-15T09:00:00Z" },
      { path: PRO, name: "Pro", openedAt: "2026-11-14T09:00:00Z" },
    ],
  });
  const user = userEvent.setup();
  renderGeneral();

  let dialog = await askRemoval(user, "Perso");
  expect(dialog).toHaveTextContent("Supprimer l’espace de travail « Perso » ?");
  expect(dialog).toHaveTextContent(PERSO);
  expect(dialog).toHaveTextContent(/Son dossier reste en place : rien n’est effacé/);
  expect(within(dialog).getByRole("checkbox", { name: "Mettre aussi le dossier à la corbeille" })).not.toBeChecked();
  await user.click(within(dialog).getByRole("button", { name: "Supprimer" }));
  await waitFor(() => expect(notifications()).toContain("« Perso » est retiré de la liste"));
  expect(useShell.getState().recentSpaces.map((space) => space.path)).toEqual([ATELIER, PRO]);
  expect(lastCall("spaces.trash")).toBeUndefined();
  expect(useShell.getState().snapshot?.path).toBe(ATELIER);

  dialog = await askRemoval(user, "Pro");
  await user.click(within(dialog).getByRole("checkbox", { name: "Mettre aussi le dossier à la corbeille" }));
  expect(dialog).toHaveTextContent(/son dossier part à la corbeille du système/);
  await user.click(within(dialog).getByRole("button", { name: "Supprimer" }));
  await waitFor(() => expect(lastCall("spaces.trash")).toEqual({ path: PRO }));
  expect(notifications()).toContain("« Pro » est à la corbeille");
  expect(useShell.getState().recentSpaces.map((space) => space.path)).toEqual([ATELIER]);
});

it("un historique vide le dit d’une phrase", async () => {
  history = [];
  renderHistory();
  expect(await screen.findByText("Aucun changement pour l’instant.")).toBeInTheDocument();
});

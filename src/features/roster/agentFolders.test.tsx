import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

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

import { invoke, onNativeEvent, pickFolder } from "../../lib/native";
import { useShell } from "../../shell/store";
import { renderWithSocle } from "../space/sections.test-helper";
import type { FolderTroubles } from "./AgentFolders";
import { AgentForm } from "./AgentForm";
import type { RosterAgent } from "./store";

const veille: RosterAgent = {
  id: "veille",
  name: "Veille",
  mission: "Surveille les clients.",
  instructions: "",
  skills: [],
  triggers: [],
  builtIn: false,
  createdBy: "user",
  available: true,
  memorySource: "agent:veille",
};

/** Rubrique « Dossiers » de la fiche (AP-16). */
describe("fiche d’un agent : dossiers du poste", () => {
  let folders: unknown[] | "hang";
  let troubles: FolderTroubles | "hang";
  let changed: (payload: unknown) => void;
  let calls: Array<{ command: string; args: Record<string, unknown> }>;

  beforeEach(() => {
    folders = [];
    troubles = {};
    calls = [];
    const listeners = new Set<(payload: unknown) => void>();
    changed = (payload) =>
      act(() => {
        for (const listener of [...listeners]) listener(payload);
      });
    vi.mocked(onNativeEvent).mockImplementation((event, listener) => {
      if (event !== "roster:changed") return () => {};
      listeners.add(listener as (payload: unknown) => void);
      return () => listeners.delete(listener as (payload: unknown) => void);
    });
    HTMLDialogElement.prototype.showModal ??= function showModal(this: HTMLDialogElement) {
      this.open = true;
    };
    HTMLDialogElement.prototype.close ??= function close(this: HTMLDialogElement) {
      this.open = false;
    };
    vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
      calls.push({ command, args: args as Record<string, unknown> });
      if (command === "skills.list" || command === "automations.list") return new Promise(() => {});
      if (command === "roster.folders.list") return folders === "hang" ? new Promise(() => {}) : folders;
      if (command === "roster.folders.check") return troubles === "hang" ? new Promise(() => {}) : troubles;
      if (command === "roster.save") return { id: "veille" };
      throw new Error(`Commande inattendue : ${command}`);
    });
  });

  const saved = () => calls.find((call) => call.command === "roster.save")?.args;

  it("un service qui ne répond jamais laisse la fiche s’enregistrer, sans toucher aux dossiers", async () => {
    folders = "hang";
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
    // La fiche est là tout de suite ; seule la rubrique attend.
    expect(screen.getByRole("textbox", { name: /Nom/ })).toHaveProperty("value", "Veille");
    expect(screen.getByText("Lecture des dossiers…")).toBeTruthy();
    const add = screen.getByRole("button", { name: "Ajouter un dossier" });
    expect(add.hasAttribute("disabled") || add.getAttribute("aria-disabled") === "true").toBe(true);
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((call) => call.command === "roster.folders.list")?.args).toEqual({ agent: "veille" });
    // Liste pas lue : `folders` n’est pas envoyé, le cœur les garde tels quels.
    expect(saved()).not.toHaveProperty("folders");
  });

  it("une liste en panne se dit, jamais comme une liste vide", async () => {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "roster.folders.list") throw new Error("base verrouillée");
      return new Promise(() => {});
    });
    renderWithSocle(<AgentForm initial={veille} onClose={() => {}} />);
    expect(await screen.findByText(/Les dossiers n’ont pas pu être lus : base verrouillée/)).toBeTruthy();
    expect(screen.getByText("Son dossier")).toBeTruthy();
  });

  it("un dossier s’ajoute par le sélecteur en lecture et écriture ; la lecture seule se choisit sur sa ligne", async () => {
    vi.mocked(pickFolder).mockResolvedValue("/Users/a/Documents/Factures");
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm onClose={onClose} />);
    expect(screen.getByText("Son dossier")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retirer Son dossier" })).toBeNull();
    await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Compta");
    await user.type(screen.getByRole("textbox", { name: /Mission/ }), "Range les factures.");
    await user.click(screen.getByRole("button", { name: "Ajouter un dossier" }));
    const list = await screen.findByRole("grid", { name: "Dossiers de Compta" });
    expect(within(list).getByText("Factures")).toBeTruthy();
    expect(within(list).queryByText("Lecture seule")).toBeNull();
    const write = within(list).getByRole("switch", { name: "Permettre l’écriture dans Factures" });
    expect(write).toHaveProperty("checked", true);
    await user.click(write);
    expect(within(list).getByText("Lecture seule")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(vi.mocked(pickFolder)).toHaveBeenCalledWith("Dossier à donner à l’agent");
    expect(saved()?.folders).toEqual([{ path: "/Users/a/Documents/Factures", writable: false }]);
  });

  it("une fiche existante montre ses dossiers ; en retirer un l’envoie sans lui", async () => {
    folders = [
      { path: "/Users/a/Documents/Factures", label: "Factures", writable: false, grantedAt: "x", grantedBy: "user" },
      { path: "/Users/a/Notes", label: "Notes", writable: true, grantedAt: "x", grantedBy: "request" },
    ];
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
    const list = await screen.findByRole("grid", { name: "Dossiers de Veille" });
    expect(within(list).getByRole("switch", { name: "Permettre l’écriture dans Notes" })).toHaveProperty(
      "checked",
      true,
    );
    await user.click(within(list).getByRole("button", { name: "Retirer Factures" }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(saved()?.folders).toEqual([{ path: "/Users/a/Notes", writable: true }]);
  });

  it("son dossier montre son chemin ; un dossier introuvable reste dans la liste et le dit", async () => {
    useShell.setState({ snapshot: { path: "/Users/a/Espace", modules: [] } as never });
    folders = [
      { path: "/Volumes/Disque/Plans", label: "Plans", writable: true, grantedAt: "x", grantedBy: "user" },
      { path: "/Users/a/Notes", label: "Notes", writable: true, grantedAt: "x", grantedBy: "user" },
    ];
    troubles = { "/Volumes/Disque/Plans": "missing" };
    renderWithSocle(<AgentForm initial={veille} onClose={() => {}} />);
    const list = await screen.findByRole("grid", { name: "Dossiers de Veille" });
    expect(within(list).getByText("/Users/a/Espace")).toBeTruthy();
    expect(await within(list).findByText("Introuvable")).toBeTruthy();
    expect(within(list).getByText("Plans")).toBeTruthy();
    // Son dossier et Notes.
    expect(within(list).getAllByText("Lecture et écriture")).toHaveLength(2);
  });

  it("la ligne dit ce que le système refuse ; en lecture seule, l’écriture ne manque plus", async () => {
    folders = [
      { path: "/Users/b/Prive", label: "Prive", writable: true, grantedAt: "x", grantedBy: "user" },
      { path: "/usr/share", label: "share", writable: true, grantedAt: "x", grantedBy: "user" },
    ];
    troubles = { "/Users/b/Prive": "refused", "/usr/share": "unwritable" };
    renderWithSocle(<AgentForm initial={veille} onClose={() => {}} />);
    const list = within(await screen.findByRole("grid", { name: "Dossiers de Veille" }));
    expect(await list.findByText("Accès refusé")).toBeTruthy();
    expect(list.getByText("Écriture refusée")).toBeTruthy();
    await userEvent.setup().click(list.getByRole("switch", { name: "Permettre l’écriture dans share" }));
    expect(list.queryByText("Écriture refusée")).toBeNull();
    expect(list.getByText("Lecture seule")).toBeTruthy();
    expect(list.getByText("Accès refusé")).toBeTruthy();
  });

  it("une vérification sans réponse ne retient pas la liste", async () => {
    folders = [{ path: "/Volumes/Partage", label: "Partage", writable: true, grantedAt: "x", grantedBy: "user" }];
    troubles = "hang";
    renderWithSocle(<AgentForm initial={veille} onClose={() => {}} />);
    const list = await screen.findByRole("grid", { name: "Dossiers de Veille" });
    expect(await within(list).findByText("Partage")).toBeTruthy();
    expect(within(list).queryByText("Introuvable")).toBeNull();
  });

  it("un dossier accordé pendant que la fiche est ouverte y entre, et l’enregistrement ne le retire pas", async () => {
    folders = [];
    vi.mocked(pickFolder).mockResolvedValue("/Users/a/Factures");
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
    const add = screen.getByRole("button", { name: "Ajouter un dossier" });
    await waitFor(() => expect(add.hasAttribute("disabled")).toBe(false));
    await user.click(add);
    const list = await screen.findByRole("grid", { name: "Dossiers de Veille" });
    await within(list).findByText("Factures");
    folders = [{ path: "/Users/a/Notes", label: "Notes", writable: true, grantedAt: "x", grantedBy: "request" }];
    changed({ agent: "veille", folders: true, harness: true });
    expect(await within(list).findByText("Notes")).toBeTruthy();
    expect(within(list).getByText("Factures")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(saved()?.folders).toEqual([
      { path: "/Users/a/Factures", writable: true },
      { path: "/Users/a/Notes", writable: true },
    ]);
  });

  it("une liste lue mais pas changée n’est pas renvoyée", async () => {
    folders = [{ path: "/Users/a/Notes", label: "Notes", writable: true, grantedAt: "x", grantedBy: "user" }];
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
    await screen.findByRole("grid", { name: "Dossiers de Veille" });
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(saved()).not.toHaveProperty("folders");
  });
});

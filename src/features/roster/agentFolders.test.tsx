import { screen, waitFor, within } from "@testing-library/react";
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
import { renderWithSocle } from "../space/sections.test-helper";
import { AgentForm } from "./AgentForm";
import type { RosterAgent } from "./store";

const veille: RosterAgent = {
  id: "veille",
  name: "Veille",
  mission: "Surveille les clients.",
  instructions: "",
  skills: [],
  withoutAsking: [],
  triggers: [],
  builtIn: false,
  status: "valid",
  createdBy: "user",
  available: true,
  memorySource: "agent:veille",
};

/** Rubrique « Dossiers » de la fiche (AP-16). */
describe("fiche d’un agent : dossiers du poste", () => {
  let folders: unknown[] | "hang";
  let calls: Array<{ command: string; args: Record<string, unknown> }>;

  beforeEach(() => {
    folders = [];
    calls = [];
    vi.mocked(onNativeEvent).mockReturnValue(() => {});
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
    await userEvent.click(screen.getByRole("button", { name: "Options avancées" }));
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
    await userEvent.click(screen.getByRole("button", { name: "Options avancées" }));
    expect(await screen.findByText(/Les dossiers n’ont pas pu être lus : base verrouillée/)).toBeTruthy();
    expect(screen.queryByText("Aucun dossier : il ne lit que son espace.")).toBeNull();
  });

  it("un dossier s’ajoute par le sélecteur en lecture seule ; l’écriture se donne sur sa ligne", async () => {
    vi.mocked(pickFolder).mockResolvedValue("/Users/a/Documents/Factures");
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm onClose={onClose} />);
    await userEvent.click(screen.getByRole("button", { name: "Options avancées" }));
    expect(screen.getByText("Aucun dossier : il ne lit que son espace.")).toBeTruthy();
    await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Compta");
    await user.type(screen.getByRole("textbox", { name: /Mission/ }), "Range les factures.");
    await user.click(screen.getByRole("button", { name: "Ajouter un dossier" }));
    const list = await screen.findByRole("grid", { name: "Dossiers de Compta" });
    expect(within(list).getByText("Factures")).toBeTruthy();
    expect(within(list).getByText("Lecture seule")).toBeTruthy();
    const write = within(list).getByRole("switch", { name: "Permettre l’écriture dans Factures" });
    expect(write).toHaveProperty("checked", false);
    await user.click(write);
    expect(within(list).getByText("Lecture et écriture")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(vi.mocked(pickFolder)).toHaveBeenCalledWith("Dossier à donner à l’agent");
    expect(saved()?.folders).toEqual([{ path: "/Users/a/Documents/Factures", writable: true }]);
  });

  it("une fiche existante montre ses dossiers ; en retirer un l’envoie sans lui", async () => {
    folders = [
      { path: "/Users/a/Documents/Factures", label: "Factures", writable: false, grantedAt: "x", grantedBy: "user" },
      { path: "/Users/a/Notes", label: "Notes", writable: true, grantedAt: "x", grantedBy: "request" },
    ];
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
    await userEvent.click(screen.getByRole("button", { name: "Options avancées" }));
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

  it("une liste lue mais pas changée n’est pas renvoyée", async () => {
    folders = [{ path: "/Users/a/Notes", label: "Notes", writable: true, grantedAt: "x", grantedBy: "user" }];
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
    await userEvent.click(screen.getByRole("button", { name: "Options avancées" }));
    await screen.findByRole("grid", { name: "Dossiers de Veille" });
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(saved()).not.toHaveProperty("folders");
  });

  it("Codex sans « Écrire dans son dossier de travail » : la limite sous Windows se dit", async () => {
    folders = [{ path: "/Users/a/Notes", label: "Notes", writable: false, grantedAt: "x", grantedBy: "user" }];
    renderWithSocle(<AgentForm initial={{ ...veille, provider: "codex" }} onClose={() => {}} />);
    await userEvent.click(screen.getByRole("button", { name: "Options avancées" }));
    expect(await screen.findByText(/Codex ne garantit pas ces limites/)).toBeTruthy();
  });
});

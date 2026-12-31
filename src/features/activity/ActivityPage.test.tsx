import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import type { ModuleSummary, Snapshot } from "../../lib/types";
import { GROUP_DELAY } from "../../shell/domainStore";
import { useNotifications } from "../../shell/notifications";
import { openActivity, useActivityView } from "../../shell/openActivity";
import { useShell } from "../../shell/store";
import { ActivityPage } from "./ActivityPage";
import { automation, callsOf, core, emit, job, refresher, resetCore, schedule } from "./testCore";

HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const modules = [
  { id: "factures", name: "Factures", sync: [] },
  { id: "support", name: "Support", sync: ["demandes"] },
  { id: "documentation", name: "Documentation", sync: [] },
] as unknown as ModuleSummary[];

const settle = () => new Promise((resolve) => setTimeout(resolve, GROUP_DELAY + 50));
const notifications = () => useNotifications.getState().items.map((item) => item.title);
const block = (title: string) =>
  screen.getByRole("heading", { name: title, hidden: true }).closest("section") as HTMLElement;

beforeEach(() => {
  resetCore();
  useNotifications.getState().clear();
  useShell.setState({ snapshot: { path: "/espace", modules } as unknown as Snapshot, view: { kind: "activity" } });
  useActivityView.setState({ tab: "track", filter: "all", module: undefined, history: {}, editing: undefined });
  core.automations = [
    automation({ lastRunAt: new Date(Date.now() - 12 * 60_000).toISOString(), lastStatus: "ok" }),
    automation({
      id: "synthese",
      name: "Synthèse du matin",
      lastStatus: "error",
      lastRunAt: new Date().toISOString(),
      lastError: "La conversation n’a pas répondu en 10 minutes.",
    }),
    automation({ id: "tri", name: "Tri des demandes", createdBy: "agent" }),
  ];
  core.schedules = [schedule({ lastRunAt: new Date().toISOString(), lastStatus: "ok" })];
  core.runs = {
    "automation:releve": [
      { at: "", ok: true, durationMs: 3100 },
      { at: "", ok: true, durationMs: 3900 },
    ],
  };
  core.refreshers = [refresher()];
  core.freshness = [
    {
      state: "jira/tickets",
      module: "jira",
      description: "Tickets ouverts",
      defaultMaxAge: 900,
      maxAge: null,
      every: 60,
    },
  ];
  core.jobs = [job()];
  core.syncs = [
    {
      module: "support",
      tables: ["demandes"],
      problems: [],
      link: {
        url: "git@exemple.fr:equipe/support.git",
        lastSync: null,
        lastError: "Le dossier partagé est hors ligne.",
        received: 0,
        sent: 0,
        conflicts: 0,
      },
    },
  ];
  core.kept = [
    {
      reference: "tickets/nettoyer-doublons",
      module: "tickets",
      moduleName: "Tickets",
      id: "nettoyer-doublons",
      description: "Supprime les tickets en double.",
      effect: "write",
      status: "toValidate",
      conversation: "c1",
      createdAt: new Date().toISOString(),
      input: {},
    },
  ];
});

describe("Suivi", () => {
  it("montre un bloc par élément qui tourne seul, avec les compteurs du filtre", async () => {
    render(<ActivityPage />);
    expect(await screen.findByRole("heading", { name: "Relevé du matin" })).toBeInTheDocument();
    for (const title of [
      "Synthèse du matin",
      "Tri des demandes",
      "Relance des impayés",
      "Tickets ouverts",
      "Import des archives",
      "Partage · Support",
      "tickets/nettoyer-doublons",
    ])
      expect(await screen.findByRole("heading", { name: title })).toBeInTheDocument();
    // Un seul modèle : l’automatisation de l’espace et la planification du module ont le même bloc.
    expect(within(block("Relance des impayés")).getByText("Factures")).toBeInTheDocument();
    expect(within(block("Relance des impayés")).getByText(/^Toutes les 15 minutes · /)).toBeInTheDocument();
    expect(within(block("Relevé du matin")).queryByText(/Automatisation|Espace/)).toBeNull();
    expect(within(block("Relevé du matin")).getByText(/à \d+:\d\d/)).toBeInTheDocument();
    expect(
      within(block("Synthèse du matin")).getByText("La conversation n’a pas répondu en 10 minutes."),
    ).toBeInTheDocument();
    expect(within(block("Partage · Support")).getByText("Le dossier partagé est hors ligne.")).toBeInTheDocument();
    expect(within(block("Relevé du matin")).getByText("Durée des 2 dernières exécutions")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^En échec.*2/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^En cours.*1/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^À valider.*1/ })).toBeInTheDocument();
    // Une notification dit l’échec du partage.
    expect(notifications()).toContain("Partage de Support en échec");
  });

  it("un passage en cours s’arrête depuis son bloc (AP-81)", async () => {
    core.automations = [automation({ id: "tri", name: "Tri des mails", running: true, lastStatus: "running" })];
    const user = userEvent.setup();
    render(<ActivityPage />);
    await screen.findByRole("heading", { name: "Tri des mails" });
    const tri = block("Tri des mails");
    if (!within(tri).queryByRole("button", { name: "Arrêter" })) {
      await user.click(within(tri).getByRole("button", { name: /actions/i }));
      await user.click(await screen.findByRole("menuitem", { name: "Arrêter" }));
    } else await user.click(within(tri).getByRole("button", { name: "Arrêter" }));
    await waitFor(() => expect(callsOf("automations.stop")).toHaveLength(1));
    expect(callsOf("automations.stop")[0]?.args).toEqual({ id: "tri" });
  });

  it("filtre par état, et par module depuis la fiche", async () => {
    const user = userEvent.setup();
    render(<ActivityPage />);
    await screen.findByRole("heading", { name: "Relevé du matin" });
    await user.click(screen.getByRole("button", { name: /^En échec.*2/ }));
    expect(screen.queryByRole("heading", { name: "Relevé du matin" })).toBeNull();
    expect(screen.getByRole("heading", { name: "Synthèse du matin" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Partage · Support" })).toBeInTheDocument();

    openActivity({ module: "factures" });
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Synthèse du matin" })).toBeNull());
    expect(screen.getByRole("heading", { name: "Relance des impayés" })).toBeInTheDocument();
    expect(screen.getByText("Module : Factures")).toBeInTheDocument();
  });

  it("une automatisation créée par l’agent est active, sans « Valider » ; une action attend l’événement, regroupé", async () => {
    const user = userEvent.setup();
    render(<ActivityPage />);
    await screen.findByRole("heading", { name: "Tri des demandes" });
    await settle();
    const before = callsOf("automations.list").length;
    expect(within(block("Tri des demandes")).queryByRole("button", { name: "Valider" })).toBeNull();
    await user.click(within(block("Tri des demandes")).getByRole("button", { name: /Plus d.actions/ }));
    await user.click(await screen.findByRole("menuitem", { name: "Mettre en pause" }));
    await waitFor(() => expect(callsOf("automations.setEnabled")).toHaveLength(1));
    await settle();
    expect(callsOf("automations.list")).toHaveLength(before);

    core.automations = core.automations.map((item) =>
      item.id === "tri" ? { ...item, status: "paused", enabled: false } : item,
    );
    emit("automations:changed");
    emit("automations:changed");
    emit("schedules:changed");
    await settle();
    expect(callsOf("automations.list")).toHaveLength(before + 1);
  });

  it("met en pause tout de suite, et revient en arrière si le cœur refuse", async () => {
    const user = userEvent.setup();
    render(<ActivityPage />);
    await screen.findByRole("heading", { name: "Relance des impayés" });
    core.failing["schedules.setEnabled"] = "Le module est figé.";
    await user.click(within(block("Relance des impayés")).getByRole("button", { name: /Plus d.actions/ }));
    await user.click(await screen.findByRole("menuitem", { name: "Mettre en pause" }));
    await waitFor(() => expect(notifications()).toContain("L’automatisation n’a pas été mise en pause"));
    expect(within(block("Relance des impayés")).getByText("Réussie")).toBeInTheDocument();
    expect(callsOf("schedules.setEnabled")[0]?.args).toEqual({ schedule: "factures/relance", enabled: false });
  });

  it("change la fraîcheur d’un état : la note du bloc suit, l’erreur est dite", async () => {
    const user = userEvent.setup();
    core.refreshers = [refresher({ maxAge: 900 })];
    render(<ActivityPage />);
    await screen.findByRole("heading", { name: "Tickets ouverts" });
    expect(within(block("Tickets ouverts")).getByText(/relu au-delà de 15 min/)).toBeInTheDocument();
    await user.click(within(block("Tickets ouverts")).getByRole("button", { name: "Régler la fraîcheur" }));
    const dialog = await screen.findByRole("dialog", { name: /Fraîcheur/ });
    await user.click(within(dialog).getByRole("button", { name: /Âge maximal/ }));
    await user.click(await screen.findByRole("option", { name: "5 min" }));
    await waitFor(() =>
      expect(within(block("Tickets ouverts")).getByText(/relu au-delà de 5 min/)).toBeInTheDocument(),
    );
    expect(callsOf("states.setMaxAge")[0]?.args).toEqual({ name: "jira/tickets", seconds: 300 });

    core.failing["states.setMaxAge"] = "Écriture impossible.";
    await user.click(within(dialog).getByRole("button", { name: /Âge maximal/ }));
    await user.click(await screen.findByRole("option", { name: "1 h" }));
    await waitFor(() => expect(notifications()).toContain("La fraîcheur n’a pas changé"));
    expect(within(block("Tickets ouverts")).getByText(/relu au-delà de 5 min/)).toBeInTheDocument();
  });

  it("le secret d’un webhook se copie sans s’afficher, et se régénère après confirmation", async () => {
    const user = userEvent.setup();
    const secret = "a".repeat(64);
    core.webhooks = [
      {
        module: "factures",
        id: "paiement",
        description: "Paiement reçu",
        function: "encaisser",
        url: "http://127.0.0.1:14731/webhooks/factures/paiement",
        lastReceivedAt: null,
        functionExists: true,
      },
    ];
    core.secrets["factures/paiement"] = secret;
    render(<ActivityPage />);
    await screen.findByRole("heading", { name: "Paiement reçu" });
    const action = async (name: string) => {
      const direct = within(block("Paiement reçu")).queryByRole("button", { name });
      if (direct) return user.click(direct);
      await user.click(within(block("Paiement reçu")).getByRole("button", { name: /Plus d.actions/ }));
      await user.click(await screen.findByRole("menuitem", { name }));
    };
    await action("Copier le secret");
    await waitFor(() => expect(notifications()).toContain("Secret copié"));
    expect(await navigator.clipboard.readText()).toBe(secret);
    expect(document.body.textContent).not.toContain(secret);
    await action("Régénérer le secret");
    await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Régénérer" }));
    await waitFor(() => expect(callsOf("webhooks.rotate")[0]?.args).toEqual({ hook: "factures/paiement" }));
  });

  it("relit un script gardé par l’agent et l’accepte", async () => {
    const user = userEvent.setup();
    render(<ActivityPage />);
    await screen.findByRole("heading", { name: "tickets/nettoyer-doublons" });
    await user.click(within(block("tickets/nettoyer-doublons")).getByRole("button", { name: "Relire" }));
    const dialog = await screen.findByRole("dialog", { name: /Relire/ });
    await user.click(within(dialog).getByRole("button", { name: "Accepter" }));
    await waitFor(() => expect(callsOf("functions.acceptKept")).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole("heading", { name: "tickets/nettoyer-doublons" })).toBeNull());
  });
});

describe("Historique", () => {
  it("montre le journal, filtré par source ou par élément", async () => {
    core.journal = [
      {
        id: 2,
        at: new Date().toISOString(),
        kind: "automation",
        subject: "synthese",
        status: "error",
        durationMs: 600_000,
        summary: "pas de réponse",
        detail: null,
      },
      {
        id: 1,
        at: new Date().toISOString(),
        kind: "schedule",
        subject: "factures/relance",
        status: "ok",
        durationMs: 1200,
        summary: "3 relances",
        detail: null,
      },
    ];
    openActivity({ history: { kind: "automation", subject: "synthese" } });
    render(<ActivityPage />);
    expect(await screen.findByText(/pas de réponse/)).toBeInTheDocument();
    expect(screen.queryByText(/3 relances/)).toBeNull();
    expect(callsOf("journal.list").at(-1)?.args).toMatchObject({ kind: "automation", subject: "synthese" });
  });
});

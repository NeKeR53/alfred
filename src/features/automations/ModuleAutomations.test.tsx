import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import type { Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useActivityView } from "../activity/open";
import { callsOf, core, emit, resetCore, schedule } from "../activity/testCore";
import { renderSections } from "../modules/settingsHarness";
import { cadence, spokenTime } from "../schedules/api";
import { useAutomationsSection } from "./ModuleAutomations";

HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const URL_PAIEMENT = "http://127.0.0.1:14731/webhooks/factures/paiement";

const useSections = () => {
  const section = useAutomationsSection("factures");
  return section ? [section] : [];
};

const notifications = () => useNotifications.getState().items.map((entry) => entry.title);

beforeEach(() => {
  resetCore();
  useNotifications.getState().clear();
  useShell.setState({ snapshot: { path: "/espace", modules: [] } as unknown as Snapshot, view: { kind: "settings" } });
});

it("écrit les rythmes en français, l’heure comme on la dit", () => {
  expect(cadence({ everyMinutes: 15, at: null })).toBe("toutes les 15 minutes");
  expect(cadence({ everyMinutes: 1, at: null })).toBe("toutes les minutes");
  expect(cadence({ everyMinutes: 120, at: null })).toBe("toutes les 2 heures");
  expect(cadence({ everyMinutes: null, at: "07:00" })).toBe("tous les jours à 7 h");
  expect(spokenTime("18:05")).toBe("18 h 05");
});

it("montre les automatisations du module dans le modèle unique, avec les actions de la page Activité", async () => {
  const user = userEvent.setup();
  renderSections(useSections);
  // Sans automatisation, la fiche du module n’en parle pas.
  await waitFor(() => expect(callsOf("schedules.list")).toHaveLength(1));
  expect(screen.queryByRole("region", { name: "Automatisations" })).toBeNull();

  core.schedules = [
    schedule({}),
    schedule({
      id: "rapport",
      description: "Rapport du matin",
      everyMinutes: null,
      at: "07:00",
      functionExists: false,
    }),
    schedule({ module: "autre", id: "x", description: "D’un autre module" }),
  ];
  core.webhooks = [
    {
      module: "factures",
      id: "paiement",
      description: "Paiement reçu",
      function: "encaisser",
      url: URL_PAIEMENT,
      lastReceivedAt: null,
      functionExists: true,
    },
  ];
  core.secrets["factures/paiement"] = "a".repeat(64);
  emit("space:changed");
  const table = await screen.findByRole("region", { name: "Automatisations" });
  expect(within(table).getByText(/^Toutes les 15 minutes · jamais lancée/)).toBeInTheDocument();
  expect(within(table).getByText(/^Tous les jours à 7 h · Fonction introuvable/)).toBeInTheDocument();
  expect(within(table).getByText(/^À chaque appel de son adresse/)).toBeInTheDocument();
  expect(within(table).getByText("À corriger")).toBeInTheDocument();
  expect(within(table).queryByText("D’un autre module")).not.toBeInTheDocument();
  expect(document.body.textContent).not.toContain("a".repeat(64));

  // Exécuter maintenant : la même action que dans Activité.
  await user.click(within(table).getAllByRole("button", { name: "Exécuter maintenant" })[0] as HTMLElement);
  await waitFor(() => expect(notifications()).toContain("Relance des impayés : passage réussi"));
  expect(callsOf("schedules.runNow")[0]?.args).toEqual({ schedule: "factures/relance" });

  // Le secret du webhook : une seule gestion, copiée sans s’afficher, régénérée après confirmation.
  const menus = within(table).getAllByRole("button", { name: /Plus d.actions/ });
  await user.click(menus.at(-1) as HTMLElement);
  await user.click(await screen.findByRole("menuitem", { name: "Copier le secret" }));
  await waitFor(() => expect(notifications()).toContain("Secret copié"));
  expect(await navigator.clipboard.readText()).toBe("a".repeat(64));
  await user.click(menus.at(-1) as HTMLElement);
  await user.click(await screen.findByRole("menuitem", { name: "Régénérer le secret" }));
  await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Régénérer" }));
  await waitFor(() => expect(callsOf("webhooks.rotate")[0]?.args).toEqual({ hook: "factures/paiement" }));

  // « Suivre dans Activité » ouvre la page, filtrée sur ce module.
  await user.click(within(table).getByRole("button", { name: "Suivre dans Activité" }));
  expect(useShell.getState().view).toEqual({ kind: "activity" });
  expect(useActivityView.getState().module).toBe("factures");
});

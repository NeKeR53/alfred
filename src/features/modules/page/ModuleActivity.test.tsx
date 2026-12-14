import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke } from "../../../lib/native";
import type { ModuleSummary, Snapshot } from "../../../lib/types";
import { useNotifications } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { useActivityView } from "../../activity/open";
import { callsOf, core, job, refresher, resetCore, schedule } from "../../activity/testCore";
import { renderWithSocle } from "../settingsHarness";
import { useModules } from "../store";
import ModuleDetail from "./ModuleDetail";

/**
 * Rubrique « Activité » de la fiche d’un module : ce qu’il lance de lui-même, son état, et ce qui s’y règle (pause,
 * rythme d’une planification, âge maximal d’une valeur relue). Les lectures sont celles de la page Activité.
 */
const factures: ModuleSummary = {
  id: "factures",
  name: "Factures",
  version: "1.0.0",
  description: "",
  readOnly: true,
  origin: null,
  hidden: false,
  requires: [],
  requiredBy: [],
  pages: 0,
  functions: 1,
  clients: [],
  webhooks: [{ id: "paiement", description: "Paiement reçu", function: "encaisser" }],
  schedules: [{ id: "relance", description: "Relance des impayés", function: "relancer", everyMinutes: 15 }],
};

const notifications = () => useNotifications.getState().items.map((entry) => entry.title);

beforeEach(() => {
  resetCore();
  useNotifications.getState().clear();
  useModules.setState({ overview: [] });
  useShell.setState({
    snapshot: {
      path: "/espace",
      name: "Démo",
      accent: null,
      sections: [],
      settingsPages: [],
      modules: [factures],
      functions: [],
      bindings: {},
      problems: [],
    } as unknown as Snapshot,
    view: { kind: "modules" } as never,
  });
});

it("s’affiche même quand le cœur ne répond jamais : le rythme déclaré, et la lecture en cours", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  renderWithSocle(<ModuleDetail moduleId="factures" />);
  const section = await screen.findByRole("region", { name: "Relance des impayés" });
  expect(within(section).getByText("Toutes les 15 minutes")).toBeInTheDocument();
  expect(within(section).getByText("Lecture en cours…")).toBeInTheDocument();
  expect(screen.getByRole("region", { name: "Paiement reçu" })).toBeInTheDocument();
});

it("montre ce que le module lance et règle la pause, le rythme et l’âge des valeurs", async () => {
  const user = userEvent.setup();
  core.schedules = [
    schedule({
      lastRunAt: new Date(Date.now() - 3 * 60_000).toISOString(),
      lastStatus: "ok",
      nextRunAt: new Date(Date.now() + 12 * 60_000).toISOString(),
    }),
  ];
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
  core.freshness = [
    {
      state: "factures/impayes",
      module: "factures",
      description: "Impayés",
      defaultMaxAge: 300,
      maxAge: null,
      every: 60,
    },
  ];
  core.refreshers = [refresher({ key: "factures/impayes|", state: "factures/impayes", description: "Impayés" })];
  core.jobs = [job({ module: "factures", status: "queued", title: "Import des relevés" })];
  renderWithSocle(<ModuleDetail moduleId="factures" />);

  // La planification : active, sa prochaine exécution, sa dernière, son rythme (celui du module).
  const section = await screen.findByRole("region", { name: "Relance des impayés" });
  const active = await within(section).findByRole("switch", { name: "Active" });
  expect(active).toBeChecked();
  expect(within(section).getByText(/Prochaine exécution dans 12 minutes/)).toBeInTheDocument();
  expect(within(section).getByText(/Réussie, il y a 3 minutes/)).toBeInTheDocument();
  expect(within(section).getByText("Celui du module : toutes les 15 minutes")).toBeInTheDocument();

  // Toutes les heures au lieu de tous les quarts d’heure : gardé par le cœur, sans réécrire le module.
  await user.click(within(section).getByRole("button", { name: "Rythme" }));
  await user.click(await screen.findByRole("menuitemradio", { name: "Toutes les heures" }));
  expect(callsOf("schedules.setCadence")[0]?.args).toEqual({
    schedule: "factures/relance",
    everyMinutes: 60,
    everySeconds: null,
    at: null,
  });
  await waitFor(() => expect(within(section).getByText("Toutes les heures")).toBeInTheDocument());
  expect(within(section).getByText("Prévu par le module")).toBeInTheDocument();
  expect(within(section).getByText("Toutes les 15 minutes")).toBeInTheDocument();

  // Une heure fixe : refusée par le cœur, le rythme revient et l’échec est dit.
  core.failing["schedules.setCadence"] = "Heure invalide.";
  await user.click(within(section).getByRole("button", { name: "Rythme" }));
  await user.click(await screen.findByRole("menuitemradio", { name: "8 h" }));
  await waitFor(() => expect(notifications()).toContain("Heure invalide."));
  expect(within(section).getByText("Toutes les heures")).toBeInTheDocument();
  delete core.failing["schedules.setCadence"];

  // Retour au rythme du module.
  await user.click(within(section).getByRole("button", { name: "Rythme" }));
  await user.click(await screen.findByRole("menuitemradio", { name: "Celui du module : toutes les 15 minutes" }));
  expect(callsOf("schedules.setCadence")[2]?.args).toEqual({
    schedule: "factures/relance",
    everyMinutes: null,
    everySeconds: null,
    at: null,
  });

  // Mettre en pause : l’interrupteur, la même commande que la page Activité.
  await user.click(active);
  expect(callsOf("schedules.setEnabled")[0]?.args).toEqual({ schedule: "factures/relance", enabled: false });
  await waitFor(() => expect(within(section).getByRole("switch", { name: "Active" })).not.toBeChecked());

  // Le webhook : son adresse ; la valeur relue : son âge maximal ; la tâche de fond, sans étiquette grise.
  const hook = screen.getByRole("region", { name: "Paiement reçu" });
  expect(within(hook).getByText("http://127.0.0.1:14731/webhooks/factures/paiement")).toBeInTheDocument();
  const values = screen.getByRole("region", { name: "Valeurs relues" });
  await user.click(within(values).getByRole("button", { name: "Impayés" }));
  await user.click(await screen.findByRole("menuitemradio", { name: "1 h" }));
  expect(callsOf("states.setMaxAge")[0]?.args).toEqual({ name: "factures/impayes", seconds: 3600 });
  expect(screen.getByText(/En attente · Fonction importer/)).toBeInTheDocument();

  // Les exécutions récentes : la page Activité, filtrée sur le module. Aucun appel par ligne.
  await user.click(screen.getByText("Ouvrir dans Activité"));
  expect(useShell.getState().view).toEqual({ kind: "activity" });
  expect(useActivityView.getState().module).toBe("factures");
  expect(callsOf("schedules.list")).toHaveLength(1);
});

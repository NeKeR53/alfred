/** Réglages › Automatisations : l’ordre des travaux, leurs gestes, ce qui répare un échec, le vide et une source muette. */
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { setLocale } from "../../i18n";
import { invoke } from "../../lib/native";
import type { ModuleSummary, Snapshot } from "../../lib/types";
import { forgetDomainStores } from "../../shell/domainStore";
import { useShell } from "../../shell/store";
import { renderSections } from "../space/sections.test-helper";
import { useActivitySections } from "./ActivitySettings";
import { automation, callsOf, core, emit, job, refresher, resetCore, schedule } from "./testCore";

const now = () => new Date().toISOString();
const jobs = () => [...document.querySelectorAll<HTMLElement>("[data-job]")];
const line = (id: string) => within(document.querySelector<HTMLElement>(`[data-job="${id}"]`) as HTMLElement);
const show = async () => {
  renderSections(useActivitySections, "Automatisations");
  await waitFor(() => expect(jobs().length).toBeGreaterThan(0));
};

beforeEach(() => {
  setLocale("fr");
  forgetDomainStores();
  resetCore();
  useShell.setState({
    snapshot: {
      path: "/espace",
      modules: [{ id: "factures", name: "Factures" }] as ModuleSummary[],
      sections: [],
    } as unknown as Snapshot,
  });
});

it("en cours, puis en échec, puis par heure ; une lecture de module ne se montre qu’en échec", async () => {
  core.automations = [
    automation({ id: "soir", name: "Le soir", trigger: { kind: "cron", cron: "0 20 * * *" } }),
    automation({ id: "matin", name: "Le matin", trigger: { kind: "cron", cron: "30 7 * * *" } }),
    automation({
      id: "casse",
      name: "Le point",
      lastStatus: "error",
      lastRunAt: now(),
      lastError: "Clé refusée\nsuite",
    }),
  ];
  core.schedules = [schedule({ running: true, lastRunAt: now(), lastStatus: "running" })];
  core.refreshers = [refresher(), refresher({ key: "k2", state: "factures/liste", lastError: "Service muet." })];
  await show();
  await waitFor(() => expect(jobs()).toHaveLength(5));
  expect(jobs().map((row) => row.dataset.job)).toEqual([
    "schedule:factures/relance",
    "automation:casse",
    "state:k2",
    "automation:matin",
    "automation:soir",
  ]);
  expect(line("automation:matin").getByText("7:30")).toBeVisible();
  expect(line("automation:casse").getByText("Clé refusée")).toBeVisible();
  expect(line("automation:casse").getByRole("button", { name: "Réparer Le point" })).toBeVisible();
});

it("arrêter, mettre en pause, lancer : chaque source a sa commande", async () => {
  const user = userEvent.setup();
  core.automations = [automation({ running: true, lastRunAt: now(), lastStatus: "running" })];
  core.schedules = [schedule({ running: true, lastRunAt: now(), lastStatus: "running" }), schedule({ id: "autre" })];
  await show();
  await user.click(await screen.findByRole("button", { name: "Arrêter Relevé du matin" }));
  expect(callsOf("automations.stop")).toEqual([{ command: "automations.stop", args: { id: "releve" } }]);
  await user.click(line("schedule:factures/relance").getByRole("button", { name: /^Arrêter/ }));
  expect(callsOf("schedules.stop")[0]?.args).toEqual({ schedule: "factures/relance" });
  await user.click(line("schedule:factures/autre").getByRole("button", { name: /^Mettre en pause/ }));
  expect(callsOf("schedules.setEnabled")[0]?.args).toEqual({ schedule: "factures/autre", enabled: false });
  expect(await line("schedule:factures/autre").findByText("En pause")).toBeVisible();
  await user.click(line("schedule:factures/autre").getByRole("button", { name: /^Lancer/ }));
  expect(callsOf("schedules.runNow")[0]?.args).toEqual({ schedule: "factures/autre" });
});

it("une tâche de fond montre son avancement, s’arrête, et s’enlève après confirmation si elle a échoué", async () => {
  const user = userEvent.setup();
  core.jobs = [job(), job({ id: "j2", title: "Copie des photos", status: "failed", error: "Disque plein" })];
  await show();
  expect(line("job:j1").getByRole("progressbar")).toHaveAttribute("aria-valuenow", "40");
  await user.click(line("job:j1").getByRole("button", { name: /^Arrêter/ }));
  expect(callsOf("jobs.cancel")[0]?.args).toEqual({ id: "j1" });
  expect(line("job:j2").getByText("Disque plein")).toBeVisible();
  await user.click(line("job:j2").getByRole("button", { name: /^Enlever/ }));
  expect(callsOf("jobs.remove")).toHaveLength(0);
  await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Retirer" }));
  await waitFor(() => expect(callsOf("jobs.remove")[0]?.args).toEqual({ id: "j2" }));
});

it("une tâche en échec recommence", async () => {
  const user = userEvent.setup();
  core.jobs = [job({ id: "j2", title: "Copie des photos", status: "failed", error: "Disque plein" })];
  await show();
  await user.click(line("job:j2").getByRole("button", { name: /^Recommencer/ }));
  await waitFor(() => expect(callsOf("jobs.resume")[0]?.args).toEqual({ id: "j2" }));
});

it("rien ne tourne : une phrase à demander ; un arrêt se dit à la place de l’heure", async () => {
  renderSections(useActivitySections, "Automatisations");
  expect(await screen.findByText("« Chaque matin, annonce-moi ma journée. »")).toBeVisible();
  expect(screen.getByRole("button", { name: "Le demander à Alfred" })).toBeVisible();
  core.automations = [automation({ lastRunAt: now(), lastStatus: "stopped" })];
  emit("automations:changed");
  expect(await screen.findByText("Arrêté")).toBeVisible();
});

it("une source en panne est nommée, une source muette ne retient pas les autres", async () => {
  core.automations = [automation()];
  core.failing["jobs.list"] = "Base occupée.";
  const real = vi.mocked(invoke).getMockImplementation() as typeof invoke;
  vi.mocked(invoke).mockImplementation(((command: string, args: never) =>
    command === "states.overview" ? new Promise(() => {}) : real(command, args)) as never);
  await show();
  expect(line("automation:releve").getByText("Relevé du matin")).toBeVisible();
  expect(await screen.findByText(/Base occupée/)).toBeVisible();
  expect(screen.getByRole("button", { name: "Réessayer" })).toBeVisible();
});

it("à l’écoute : depuis quand, sans « Lancer » ; en pause, elle s’arrête", async () => {
  const user = userEvent.setup();
  const since = new Date();
  since.setHours(0, 5, 0, 0);
  core.automations = [
    automation({
      id: "ecouter",
      name: "Écouter",
      trigger: { kind: "continuous" },
      listeningSince: since.toISOString(),
      // La panne d’avant est réglée.
      lastStatus: "error",
      lastError: "Injoignable",
      lastRunAt: now(),
    }),
  ];
  await show();
  const row = line("automation:ecouter");
  expect(row.getByText(/^À l’écoute depuis 0?0:05$/)).toBeVisible();
  expect(row.queryByText("Injoignable")).toBeNull();
  expect(row.queryByRole("button", { name: /^Lancer/ })).toBeNull();
  await user.click(row.getByRole("button", { name: /^Mettre en pause/ }));
  expect(callsOf("automations.setEnabled")[0]?.args).toEqual({ id: "ecouter", enabled: false });
});

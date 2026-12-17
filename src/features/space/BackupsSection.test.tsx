import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { hoverRow } from "../../../tests/support/rows";
import { invoke, onNativeEvent } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { type BackupInfo, formatSize, useBackupsRubric, useTransferSections } from "./BackupsSection";
import { renderSections } from "./sections.test-helper";

const snapshot = {
  path: "/x",
  name: "Atelier",
  modules: [
    { id: "notes", name: "Carnet" },
    { id: "suivi", name: "Suivi" },
  ],
} as unknown as Snapshot;

let backups: BackupInfo[];
let copyDir: string | undefined;
let calls: Array<{ command: string; args: Record<string, unknown> }>;

beforeEach(() => {
  calls = [];
  copyDir = undefined;
  useNotifications.getState().clear();
  backups = [
    {
      id: "20261116-080000-quotidienne",
      createdAt: "2026-11-16T07:00:00Z",
      reason: "quotidienne",
      size: 2048,
      modules: [{ id: "notes", tables: 1, rows: 3, files: 0 }],
    },
  ];
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    switch (command) {
      case "backups.list":
        return backups;
      case "backups.settings":
        return { keep: 14, ...(copyDir ? { copyDir } : {}) };
      case "backups.setSettings":
        return { keep: (args as { keep: number }).keep };
      case "backups.create": {
        const backup: BackupInfo = { ...backups[0], id: "b2", reason: "manuelle", createdAt: "2026-11-16T09:00:00Z" };
        backups = [backup, ...backups];
        return backup;
      }
      case "backups.restore":
        return backups[0];
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  });
});

it("liste les sauvegardes, en fait une et restaure un seul module après confirmation", async () => {
  const user = userEvent.setup();
  renderSections(() => useBackupsRubric(snapshot), "Sauvegardes");
  const table = await screen.findByRole("grid", { name: "Sauvegardes de l’espace de travail" });
  expect(screen.getByRole("heading", { name: "Sauvegardes de l’espace « Atelier »" })).toBeInTheDocument();
  expect(within(table).getByText("Quotidienne")).toBeInTheDocument();
  expect(within(table).getByText("2 Ko")).toBeInTheDocument();

  await user.click(screen.getByRole("button", { name: /Copies quotidiennes gardées/ }));
  await user.click(await screen.findByRole("option", { name: "30 jours" }));
  await waitFor(() => expect(calls.some((call) => call.command === "backups.setSettings")).toBe(true));
  expect(calls.find((call) => call.command === "backups.setSettings")?.args).toEqual({ keep: 30 });

  await user.click(screen.getByRole("button", { name: "Sauvegarder maintenant" }));
  await waitFor(() => expect(within(table).getByText("Manuelle")).toBeInTheDocument());
  expect(useNotifications.getState().items.map((item) => item.title)).toContain("Sauvegarde faite");

  hoverRow(within(table).getByText("Quotidienne"));
  const older = within(table).getByRole("button", { name: /Actions de la sauvegarde/ });
  await user.click(older);
  await user.click(screen.getByRole("menuitem", { name: "Seulement « Carnet »" }));
  const dialog = await screen.findByRole("alertdialog");
  expect(within(dialog).getByText(/les données du module « Carnet »/)).toBeInTheDocument();
  await user.click(within(dialog).getByRole("button", { name: "Restaurer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "backups.restore")?.args).toEqual({
      id: "20261116-080000-quotidienne",
      module: "notes",
    }),
  );
});

it("écrit les tailles en unités françaises", () => {
  expect(formatSize(512)).toBe("512 o");
  expect(formatSize(1536)).toBe("1,5 Ko");
  expect(formatSize(30 * 1024 * 1024)).toBe("30 Mo");
});

it("dit dans son état où vont les copies : sur cet ordinateur seulement, ou aussi dans un autre dossier", async () => {
  const { unmount } = renderSections(() => useBackupsRubric(snapshot), "Sauvegardes");
  expect(await screen.findByText(/Dernière sauvegarde : .*, sur cet ordinateur seulement/)).toBeInTheDocument();
  // Sans dossier de copie, la ligne le marque « À faire », sans afficher de chemin.
  expect(screen.getByText("À faire")).toBeInTheDocument();
  unmount();

  copyDir = "/Volumes/Disque externe/Alfred";
  renderSections(() => useBackupsRubric(snapshot), "Sauvegardes");
  expect(await screen.findByText("Une copie va aussi dans « Alfred ».")).toBeInTheDocument();
  expect(await screen.findByText(/Dernière sauvegarde : .*, avec une copie dans un autre dossier/)).toBeInTheDocument();
  expect(screen.queryByText("/Volumes/Disque externe/Alfred")).not.toBeInTheDocument();
});

it("sans aucune copie, l’état le dit ; une liste illisible ne passe pas pour « aucune sauvegarde »", async () => {
  backups = [];
  const { unmount } = renderSections(() => useBackupsRubric(snapshot), "Sauvegardes");
  expect(await screen.findByText("Aucune sauvegarde pour l’instant")).toBeInTheDocument();
  unmount();

  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "backups.list") throw new Error("Disque illisible");
    if (command === "backups.settings") return { keep: 14 };
    throw new Error(`Commande inattendue : ${command}`);
  });
  renderSections(() => useBackupsRubric({ ...snapshot, path: "/autre" } as Snapshot), "Sauvegardes");
  expect(await screen.findByText("Disque illisible")).toBeInTheDocument();
});

it("« Exporter et importer » propose les deux gestes sur les données d’un module", () => {
  renderSections(() => useTransferSections(snapshot), "Exporter et importer");
  expect(screen.getByText("Exporter les données d’un module")).toBeInTheDocument();
  expect(screen.getByText("Importer des données")).toBeInTheDocument();
});

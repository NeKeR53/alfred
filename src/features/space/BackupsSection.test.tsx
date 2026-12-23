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

import { messages } from "../../i18n";
import { formatSize } from "../../lib/formatSize";
import { invoke, onNativeEvent } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { type BackupInfo, backupDays, useBackupsView } from "./BackupsSection";
import { renderSections } from "./sections.test-helper";

/** Heure du 16 novembre à l’heure du poste : la CI est à l’heure universelle, un poste à l’heure de Paris. */
const at = (hour: number) => new Date(2026, 10, 16, hour).toISOString();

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
      createdAt: at(8),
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
        const backup: BackupInfo = { ...backups[0], id: "b2", reason: "manuelle", createdAt: at(10) };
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

const show = (space: Snapshot = snapshot) => renderSections(() => useBackupsView(space), "Sauvegardes");
const daily = "Lundi 16 novembre";

it("montre un jour par barre, en fait une et restaure un seul module après confirmation", async () => {
  const user = userEvent.setup();
  show();
  const bars = await screen.findByRole("listbox", { name: "Revenir à" });
  expect(within(bars).getAllByRole("option")).toHaveLength(1);
  // Rien à restaurer tant qu’aucun jour n’est choisi.
  expect(screen.queryByRole("button", { name: "Tout restaurer" })).toBeNull();

  await user.click(screen.getByRole("radio", { name: "30 jours" }));
  await waitFor(() => expect(calls.find((call) => call.command === "backups.setSettings")?.args).toEqual({ keep: 30 }));

  await user.click(screen.getByRole("button", { name: "Sauvegarder maintenant" }));
  await waitFor(() =>
    expect(useNotifications.getState().items.map((item) => item.title)).toContain("Sauvegarde faite"),
  );

  // Le jour a deux copies : la dernière d’abord, l’autre par son heure.
  await user.click(within(bars).getByRole("option", { name: new RegExp(daily) }));
  await user.click(screen.getByRole("button", { name: /10[:h]00/ }));
  await user.click(await screen.findByRole("menuitemradio", { name: /copie du jour/ }));
  await user.click(screen.getByRole("button", { name: "Un seul module" }));
  await user.click(await screen.findByRole("menuitem", { name: "Carnet" }));
  const dialog = await screen.findByRole("alertdialog");
  expect(within(dialog).getByText(/les données du module « Carnet »/)).toBeInTheDocument();
  expect(calls.some((call) => call.command === "backups.restore")).toBe(false);
  await user.click(within(dialog).getByRole("button", { name: "Restaurer" }));
  await waitFor(() =>
    expect(calls.find((call) => call.command === "backups.restore")?.args).toEqual({
      id: "20261116-080000-quotidienne",
      module: "notes",
    }),
  );
});

it("range les copies par jour, du plus ancien au plus récent ; au-delà de 60 jours, le premier porte le reste", () => {
  const [one] = backups;
  if (!one) throw new Error("sans copie");
  const many = Array.from({ length: 70 }, (_, index) => ({
    ...one,
    id: `b${index}`,
    createdAt: new Date(Date.UTC(2026, 10, 16 - index, 12)).toISOString(),
  }));
  const days = backupDays(many);
  expect(days).toHaveLength(60);
  expect(days.at(-1)?.backups.map((backup) => backup.id)).toEqual(["b0"]);
  expect(days[0]?.backups).toHaveLength(11);
  expect(days.flatMap((day) => day.backups)).toHaveLength(70);
});

it("écrit les tailles en unités françaises", () => {
  expect(formatSize(512)).toBe("512 o");
  expect(formatSize(1500)).toBe("1,5 Ko");
  expect(formatSize(30_000_000)).toBe("30 Mo");
});

it("dit où vont les copies : sur cet ordinateur seulement, ou aussi sur un disque ; une copie en échec se dit", async () => {
  const { unmount } = show();
  expect(await screen.findByText("Ajouter un disque")).toBeInTheDocument();
  unmount();

  copyDir = "/Volumes/Disque externe/Alfred";
  if (backups[0]) backups[0].copyError = "disque absent";
  show();
  expect(await screen.findByText("Alfred")).toBeInTheDocument();
  expect(screen.queryByText("Ajouter un disque")).toBeNull();
  expect(await screen.findByText(/disque absent/)).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Réessayer" })).toBeInTheDocument();
  expect(screen.queryByText("/Volumes/Disque externe/Alfred")).toBeNull();
});

it("sans aucune copie, la page le dit ; une liste illisible ne passe pas pour « aucune sauvegarde »", async () => {
  backups = [];
  const none = messages().rubrics.backups.none;
  const { unmount } = show();
  expect(await screen.findByText(none)).toBeInTheDocument();
  unmount();

  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "backups.list") throw new Error("Disque illisible");
    return { keep: 14 };
  });
  show({ ...snapshot, path: "/autre" } as Snapshot);
  expect(await screen.findByText("Disque illisible")).toBeInTheDocument();
  expect(screen.queryByText(none)).toBeNull();
});

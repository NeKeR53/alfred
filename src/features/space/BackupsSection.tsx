import { Download, FolderOpen, FolderX, MoreHorizontal, Upload, type X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Alert, DropdownMenu, type SettingsSection, Table, type TableColumn, useConfirm } from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { formatNumber, formatDate as formatWith } from "../../i18n/format";
import { inTauri, invoke, onNativeEvent, pickFile, pickFolder } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { ModuleExportDialog } from "./ModuleDataDialog";

export interface BackupInfo {
  id: string;
  createdAt: string;
  reason: "quotidienne" | "migration" | "manuelle" | "restauration" | "import";
  note?: string;
  size: number;
  modules: { id: string; tables: number; rows: number; files: number }[];
  copyError?: string;
}

interface BackupSettings {
  keep: number;
  copyDir?: string;
}

const KEEP_CHOICES = [7, 14, 30, 60];

function formatDate(iso: string): string {
  return formatWith(iso, { dateStyle: "medium", timeStyle: "short" });
}

export function formatSize(bytes: number): string {
  const [byte, ...units] = messages().backups.sizeUnits;
  if (bytes < 1024) return `${bytes} ${byte}`;
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${formatNumber(value, { maximumFractionDigits: value < 10 ? 1 : 0 })} ${units[unit]}`;
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function moduleName(snapshot: Snapshot, id: string): string {
  return snapshot.modules.find((module) => module.id === id)?.name ?? id;
}

const icon = (Icon: typeof X) => <Icon size={16} aria-hidden="true" />;

type BackupRow = BackupInfo & { when: string; kind: string; weight: string };

function columns(t: AlfredMessages): TableColumn[] {
  return [
    { id: "when", label: t.backups.columns.when, width: 170 },
    // La première colonne a sa largeur et se règle : le type prend la place restante (Table, D-530).
    { id: "kind", label: t.backups.columns.kind, grow: true },
    { id: "weight", label: t.backups.columns.weight, width: 90, align: "end" },
  ];
}

/**
 * Sauvegardes des données des modules (base et fichiers, hors de l’historique git) : réglages, liste des copies,
 * restauration de tout l’espace de travail ou d’un module, export et import des données d’un module.
 */
export function useBackupsSection(snapshot: Snapshot | null): SettingsSection {
  const t = useT();
  const [backups, setBackups] = useLastKnown<BackupInfo[] | undefined>("sauvegardes/liste", undefined);
  const [settings, setSettings] = useLastKnown<BackupSettings | undefined>("sauvegardes/reglages", undefined);
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(true);
  /** Modale d’export ou d’import des données d’un module. */
  const [transfer, setTransfer] = useState<"export" | "import">();
  const confirm = useConfirm();
  const asked = useRef(0);
  const space = snapshot?.path;
  const modules = snapshot?.modules ?? [];
  const nameOf = (id: string) => (snapshot ? moduleName(snapshot, id) : id);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `space` relit les sauvegardes quand l’espace change.
  const load = useCallback(async () => {
    const request = ++asked.current;
    const latest = () => request === asked.current;
    setLoading(true);
    // Les réglages ne dépendent pas de la liste des copies (disque) : chacun s’affiche dès qu’il est lu.
    const outcomes = await Promise.allSettled([
      invoke<BackupInfo[]>("backups.list").then((list) => latest() && setBackups(list)),
      invoke<BackupSettings>("backups.settings").then((current) => latest() && setSettings(current)),
    ]);
    if (!latest()) return;
    const failed = outcomes.find((outcome) => outcome.status === "rejected");
    setError(failed ? errorMessage(failed.reason) : undefined);
    setLoading(false);
  }, [space, setBackups, setSettings]);

  useEffect(() => {
    if (!space) return;
    void load();
    const stops = [onNativeEvent("backups:changed", () => void load()), onCoreCatchUp(load)];
    return () => {
      for (const stop of stops) stop();
    };
  }, [load, space]);

  /** Un échec rejette : la ligne reprend l’ancienne valeur et le signale (D-204). */
  const changeSettings = async (next: Partial<BackupSettings>) => {
    setSettings(await invoke<BackupSettings>("backups.setSettings", next));
  };

  const changeOrReport = async (next: Partial<BackupSettings>) => {
    try {
      await changeSettings(next);
    } catch (failure) {
      notify({ title: t.backups.notChanged, description: errorMessage(failure), tone: "error" });
    }
  };

  const chooseCopyDir = async () => {
    const dir = await pickFolder(t.backups.copyDirPick);
    if (dir) await changeOrReport({ copyDir: dir });
  };

  const backupNow = async () => {
    try {
      const backup = await invoke<BackupInfo>("backups.create");
      notify({
        title: t.backups.done,
        description: backup.copyError ? t.backups.copyFailed(backup.copyError) : undefined,
        tone: backup.copyError ? "warning" : "success",
      });
      await load();
    } catch (failure) {
      notify({ title: t.backups.failed, description: errorMessage(failure), tone: "error" });
    }
  };

  const restore = async (backup: BackupInfo, target?: string) => {
    const what = target ? t.backups.moduleData(nameOf(target)) : t.backups.allData;
    const accepted = await confirm({
      title: t.backups.restoreTitle(what, formatDate(backup.createdAt)),
      message: target ? t.backups.restoreModuleMessage : t.backups.restoreAllMessage,
      confirmLabel: t.backups.restore,
      tone: "danger",
    });
    if (!accepted) return;
    try {
      await invoke("backups.restore", { id: backup.id, ...(target ? { module: target } : {}) });
      notify({ title: t.backups.restored, description: formatDate(backup.createdAt), tone: "success" });
      await load();
    } catch (failure) {
      notify({ title: t.backups.restoreFailed, description: errorMessage(failure), tone: "error" });
    }
  };

  const remove = async (backup: BackupInfo) => {
    const accepted = await confirm({
      title: t.backups.deleteTitle(formatDate(backup.createdAt)),
      message: t.backups.deleteMessage,
      confirmLabel: t.backups.delete,
      tone: "danger",
    });
    if (!accepted) return;
    try {
      await invoke("backups.delete", { id: backup.id });
      await load();
    } catch (failure) {
      notify({ title: t.backups.notDeleted, description: errorMessage(failure), tone: "error" });
    }
  };

  const importModule = async (module: string) => {
    setTransfer(undefined);
    const path = await pickFile(t.backups.importPick);
    if (!path) return;
    const accepted = await confirm({
      title: t.backups.importTitle(nameOf(module)),
      message: t.backups.importMessage,
      confirmLabel: t.backups.import,
      tone: "danger",
    });
    if (!accepted) return;
    try {
      await invoke("backups.importModule", { module, path });
      notify({ title: t.backups.imported, description: nameOf(module), tone: "success" });
      await useShell.getState().refresh();
    } catch (failure) {
      notify({ title: t.backups.importFailed, description: errorMessage(failure), tone: "error" });
    }
  };

  const keep = settings?.keep ?? 14;
  const rows: BackupRow[] = (backups ?? []).map((backup) => ({
    ...backup,
    when: formatDate(backup.createdAt),
    kind: backup.note ? `${t.backups.reasons[backup.reason]} (${backup.note})` : t.backups.reasons[backup.reason],
    weight: formatSize(backup.size),
  }));

  return {
    id: "backups",
    title: t.backups.title,
    description: t.backups.description,
    actions: [
      { id: "create", label: t.backups.now, primary: true, onPress: backupNow },
      { id: "reload", label: t.backups.reload, kind: "refresh", onPress: load },
    ],
    settings: [
      {
        id: "keep",
        type: "select",
        label: t.backups.keep,
        description: t.backups.keepDescription,
        value: String(keep),
        isDisabled: !settings,
        width: "sm",
        options: [...new Set([...KEEP_CHOICES, keep])]
          .sort((a, b) => a - b)
          .map((days) => ({ id: String(days), label: t.backups.days(days) })),
        onChange: (value) => changeSettings({ keep: Number(value) }),
      },
      {
        id: "copy",
        type: "item",
        label: t.backups.copy,
        description: settings?.copyDir ?? t.backups.copyDescription,
        actions: [
          {
            id: "choose",
            label: settings?.copyDir ? t.backups.changeFolder : t.backups.chooseFolder,
            icon: icon(FolderOpen),
            isHidden: !inTauri,
            isDisabled: !settings,
            onPress: chooseCopyDir,
          },
          {
            id: "stop",
            label: t.backups.stopCopy,
            icon: icon(FolderX),
            isHidden: !settings?.copyDir,
            onPress: () => changeOrReport({ copyDir: "" }),
          },
        ],
      },
      ...(modules.length > 0 && inTauri
        ? [
            {
              id: "module-data",
              type: "item" as const,
              label: t.backups.moduleDataTitle,
              description: t.backups.moduleDataDescription,
              actions: [
                {
                  id: "export",
                  label: t.backups.exportAction,
                  icon: icon(Download),
                  onPress: () => setTransfer("export"),
                },
                {
                  id: "import",
                  label: t.backups.importAction,
                  icon: icon(Upload),
                  onPress: () => setTransfer("import"),
                },
              ],
            },
          ]
        : []),
    ],
    // Le tableau touche les bords de la rubrique ; les lignes de réglage et l’alerte gardent la marge (D-668).
    joined: true,
    content: (
      <>
        {error ? (
          <Alert announce tone="danger" title={t.backups.unreadable}>
            {error}
          </Alert>
        ) : null}
        <Table
          label={t.backups.table}
          columns={columns(t)}
          rows={rows}
          density="compact"
          isLoading={loading && backups === undefined}
          rowActions={(backup) => [
            {
              icon: icon(MoreHorizontal),
              label: t.backups.rowActions(backup.when),
              menu: (
                <>
                  <DropdownMenu.Section title={t.backups.restoreSection}>
                    <DropdownMenu.Item label={t.backups.everything} onAction={() => void restore(backup)} />
                    {backup.modules.map((saved) => (
                      <DropdownMenu.Item
                        key={saved.id}
                        label={t.backups.only(nameOf(saved.id))}
                        onAction={() => void restore(backup, saved.id)}
                      />
                    ))}
                  </DropdownMenu.Section>
                  <DropdownMenu.Separator />
                  <DropdownMenu.Item label={t.backups.deleteBackup} danger onAction={() => void remove(backup)} />
                </>
              ),
            },
          ]}
        />
        {transfer ? (
          <ModuleExportDialog
            modules={modules}
            onClose={() => setTransfer(undefined)}
            onImport={transfer === "import" ? (module) => void importModule(module) : undefined}
          />
        ) : null}
      </>
    ),
  };
}

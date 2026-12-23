/**
 * Rubrique « Sauvegardes » : où vont les copies, à quel jour revenir, combien on en garde. Une barre par jour ; un jour
 * à plusieurs copies laisse choisir laquelle.
 *
 * Chemin de chargement : la chaîne « ordinateur → disque » et la dernière liste connue tout de suite ; `backups.list`
 * et `backups.settings` partent ensemble, sans réseau. Un disque de copie absent se dit sous la chaîne, les jours
 * restent ; une liste illisible le dit, elle n’est jamais prise pour « aucune sauvegarde ».
 */
import { Archive, ChevronDown, HardDrive, Laptop, Package, Pencil, Plus, RotateCcw, Trash2 } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  Alert,
  Button,
  type ChainPoint,
  DropdownMenu,
  EmptyState,
  type HistoryBar,
  HistoryBars,
  IconButton,
  LinkChain,
  type Setting,
  type SettingsSection,
  Stack,
  useConfirm,
} from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { formatNumber, formatDate as formatWith } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { inTauri, invoke, onNativeEvent, pickFolder } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { onCoreCatchUp } from "../../shell/coreLag";
import { listIcon } from "../../shell/icons";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import type { RubricView } from "../../shell/types";
import { moduleTile } from "../modules/moduleTile";
import { LoadingRows } from "./SpaceSettings";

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

/** Une taille en Ko, Mo ou Go de 1 000, comme `FormattedValue` de socle-ui : une même page ne compte pas de deux façons. */
export function formatSize(bytes: number): string {
  const [byte, ...units] = messages().backups.sizeUnits;
  if (bytes < 1000) return `${bytes} ${byte}`;
  let value = bytes / 1000;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return `${formatNumber(value, { maximumFractionDigits: value < 10 ? 1 : 0 })} ${units[unit]}`;
}

function moduleName(snapshot: Snapshot, id: string): string {
  return snapshot.modules.find((module) => module.id === id)?.name ?? id;
}

/** Barres au plus (socle-ui, `HistoryBars`) : une copie plus ancienne se choisit sous la première barre. */
const MAX_DAYS = 60;

/** Les copies d’un jour, de la plus récente à la plus ancienne. */
interface BackupDay {
  id: string;
  label: string;
  backups: BackupInfo[];
}

const dayKey = (iso: string) => {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`;
};

/** « Dimanche 6 décembre », avec l’année si ce n’est pas celle-ci. */
function dayName(iso: string): string {
  const isThisYear = new Date(iso).getFullYear() === new Date().getFullYear();
  const name = formatWith(iso, {
    weekday: "long",
    day: "numeric",
    month: "long",
    ...(isThisYear ? {} : { year: "numeric" as const }),
  });
  return name.charAt(0).toUpperCase() + name.slice(1);
}

/** Les copies rangées par jour, du plus ancien au plus récent. Au-delà de 60 jours, le premier porte le reste. */
export function backupDays(backups: readonly BackupInfo[]): BackupDay[] {
  const days = new Map<string, BackupInfo[]>();
  for (const backup of [...backups].sort((a, b) => b.createdAt.localeCompare(a.createdAt))) {
    const key = dayKey(backup.createdAt);
    const same = days.get(key);
    if (same) same.push(backup);
    else days.set(key, [backup]);
  }
  const all = [...days].map(([id, own]) => ({ id, label: dayName(own[0]?.createdAt ?? id), backups: own }));
  const shown = all.slice(0, MAX_DAYS);
  const oldest = shown.at(-1);
  if (oldest && all.length > shown.length)
    shown[shown.length - 1] = {
      ...oldest,
      label: messages().rubrics.backups.andBefore(oldest.label),
      backups: all.slice(MAX_DAYS - 1).flatMap((day) => day.backups),
    };
  return shown.reverse();
}

/** Ce qu’une copie a de particulier : « avant la mise à jour de Devis ». Celle du jour n’a rien à dire. */
function markOf(t: AlfredMessages, backup: BackupInfo, nameOf: (id: string) => string): string | undefined {
  const { marks } = t.rubrics.backups;
  if (backup.reason === "quotidienne") return undefined;
  if (backup.reason === "migration") return marks.migration(nameOf((backup.note ?? "").split(":")[0]?.trim() ?? ""));
  return marks[backup.reason];
}

interface BackupsData {
  backups: BackupInfo[] | undefined;
  settings: BackupSettings | undefined;
  error: string | undefined;
  loading: boolean;
  load: () => Promise<void>;
  setSettings: (next: BackupSettings) => void;
}

/**
 * Liste des sauvegardes et réglages (dossier de copie, durée) de l’espace ouvert. Les deux lectures partent ensemble
 * et chacune s’affiche dès qu’elle répond ; la dernière valeur connue reste affichée pendant une relecture.
 */
export function useBackupsData(space: string | undefined): BackupsData {
  const [backups, setBackups] = useLastKnown<BackupInfo[] | undefined>("sauvegardes/liste", undefined);
  const [settings, setSettings] = useLastKnown<BackupSettings | undefined>("sauvegardes/reglages", undefined);
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(true);
  const asked = useRef(0);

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

  return { backups, settings, error, loading, load, setSettings };
}

/** Rubrique « Sauvegardes » de l’espace ouvert. */
export function useBackupsView(snapshot: Snapshot | null): RubricView {
  const t = useT();
  const r = t.rubrics.backups;
  const { backups, settings, error, load, setSettings } = useBackupsData(snapshot?.path);
  const confirm = useConfirm();
  const [chosen, setChosen] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const nameOf = (id: string) => (snapshot ? moduleName(snapshot, id) : id);
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });

  /** Un échec rejette : la ligne reprend l’ancienne valeur et le signale (D-204). */
  const changeSettings = async (next: Partial<BackupSettings>) => {
    setSettings(await invoke<BackupSettings>("backups.setSettings", next));
  };
  const chooseCopyDir = async () => {
    const dir = await pickFolder(t.backups.copyDirPick);
    if (dir) await changeSettings({ copyDir: dir }).catch(failed(t.backups.notChanged));
  };

  const backupNow = async () => {
    setSaving(true);
    await invoke<BackupInfo>("backups.create")
      .then(async (backup) => {
        notify({
          title: t.backups.done,
          description: backup.copyError ? t.backups.copyFailed(backup.copyError) : undefined,
          tone: backup.copyError ? "warning" : "success",
        });
        await load();
      }, failed(t.backups.failed))
      .finally(() => setSaving(false));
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
    await invoke("backups.restore", { id: backup.id, ...(target ? { module: target } : {}) }).then(async () => {
      notify({ title: t.backups.restored, description: formatDate(backup.createdAt), tone: "success" });
      await load();
    }, failed(t.backups.restoreFailed));
  };

  const remove = async (backup: BackupInfo) => {
    const accepted = await confirm({
      title: t.backups.deleteTitle(formatDate(backup.createdAt)),
      message: t.backups.deleteMessage,
      confirmLabel: t.backups.delete,
      tone: "danger",
    });
    if (!accepted) return;
    await invoke("backups.delete", { id: backup.id }).then(load, failed(t.backups.notDeleted));
  };

  const days = backupDays(backups ?? []);
  const day = days.find((one) => one.backups.some((backup) => backup.id === chosen));
  const backup = day?.backups.find((one) => one.id === chosen);
  const last = days.at(-1);
  const isLastToday = last?.id === dayKey(new Date().toISOString());
  const bars = days.map((one): HistoryBar => {
    const marks = [...new Set(one.backups.map((own) => markOf(t, own, nameOf)).filter((mark) => mark !== undefined))];
    return {
      id: one.id,
      label: one.label,
      value: one.backups[0]?.size ?? 0,
      ...(marks.length ? { mark: marks.join(", ") } : {}),
    };
  });

  const copyDir = settings?.copyDir;
  const disk = copyDir ? folderName(copyDir) : "";
  // La dernière sauvegarde dit si sa copie est arrivée sur le disque.
  const copyError = copyDir ? backups?.[0]?.copyError : undefined;
  const target: ChainPoint = copyDir
    ? {
        id: "disk",
        label: disk,
        icon: <HardDrive />,
        state: copyError ? "error" : "on",
        ...(inTauri
          ? { action: { label: r.changeDisk, icon: listIcon(Pencil), onPress: () => void chooseCopyDir() } }
          : {}),
      }
    : {
        id: "disk",
        label: r.addDisk,
        icon: <Plus />,
        state: "missing",
        ...(inTauri && settings ? { onPress: () => void chooseCopyDir() } : {}),
      };

  const keep = settings?.keep ?? 14;
  const durations = [...new Set([...KEEP_CHOICES, keep])]
    .sort((a, b) => a - b)
    .map((count) => ({ id: String(count), label: t.backups.days(count) }));
  const keepBase = {
    id: "keep",
    label: r.keep,
    value: String(keep),
    options: durations,
    isDisabled: !settings,
    onChange: (value: string) => changeSettings({ keep: Number(value) }),
  };
  // Une durée écrite à la main dans le fichier s’ajoute : cinq choix ne tiennent plus en segments.
  const keepSetting: Setting =
    durations.length > KEEP_CHOICES.length
      ? { ...keepBase, type: "select", width: "sm" }
      : { ...keepBase, type: "choice", display: "segments" };

  const sections: SettingsSection[] = [
    {
      id: "copy",
      content: (
        <Stack gap={16}>
          <LinkChain
            label={copyError ? r.chain.failed(disk) : copyDir ? r.chain.copied(disk) : r.chain.none}
            isActive={saving}
            steps={[{ id: "computer", label: r.thisComputer, icon: <Laptop /> }, target]}
          />
          {copyError ? (
            <Alert tone="danger" action={{ label: t.common.retry, onPress: () => void backupNow() }}>
              {r.copyFailed(copyError)}
            </Alert>
          ) : null}
        </Stack>
      ),
    },
    {
      id: "backups",
      title: r.backTo,
      content: (
        <Stack gap={16}>
          {error ? (
            <Alert
              announce
              tone="danger"
              title={t.backups.unreadable}
              action={{ label: t.common.retry, onPress: () => void load() }}
            >
              {error}
            </Alert>
          ) : null}
          {backups === undefined ? (
            error ? null : (
              <LoadingRows label={r.reading} />
            )
          ) : bars.length === 0 ? (
            error ? null : (
              <EmptyState size="compact" title={r.none} />
            )
          ) : (
            <HistoryBars
              label={r.backTo}
              items={bars}
              selectedId={day?.id ?? null}
              onSelectionChange={(id) => setChosen(days.find((one) => one.id === id)?.backups[0]?.id ?? null)}
              {...(isLastToday ? { endLabel: r.today } : {})}
              {...(backup ? { detail: formatSize(backup.size) } : {})}
              actions={
                day && backup ? (
                  <>
                    {day.backups.length > 1 ? (
                      <CopyMenu day={day} chosen={backup.id} onChoose={setChosen} nameOf={nameOf} />
                    ) : null}
                    <Button variant="primary" icon={listIcon(RotateCcw)} onPress={() => void restore(backup)}>
                      {r.restoreAll}
                    </Button>
                    {backup.modules.length > 0 ? (
                      <DropdownMenu
                        label={r.oneModule}
                        placement="bottom end"
                        trigger={<Button icon={listIcon(Package)}>{r.oneModule}</Button>}
                      >
                        {backup.modules.map(({ id }) => (
                          <DropdownMenu.Item
                            key={id}
                            label={nameOf(id)}
                            icon={moduleTile(id, snapshot?.sections).icon}
                            onAction={() => void restore(backup, id)}
                          />
                        ))}
                      </DropdownMenu>
                    ) : null}
                    <IconButton icon={listIcon(Trash2)} label={r.remove} onPress={() => void remove(backup)} />
                  </>
                ) : undefined
              }
            />
          )}
        </Stack>
      ),
    },
    { id: "keep", settings: [keepSetting] },
  ];

  return {
    sections: snapshot
      ? sections
      : [{ id: "none", content: <EmptyState title={t.space.noSpace} description={t.space.noSpaceHint} /> }],
    actions: snapshot
      ? [
          { id: "create", label: t.backups.now, icon: listIcon(Archive), primary: true, onPress: backupNow },
          ...(copyDir
            ? [
                {
                  id: "stop",
                  label: t.backups.stopCopy,
                  onPress: () => changeSettings({ copyDir: "" }).catch(failed(t.backups.notChanged)),
                },
              ]
            : []),
        ]
      : [],
  };
}

/** Un jour à plusieurs copies : laquelle reprendre, par son heure et sa raison. */
function CopyMenu({
  day,
  chosen,
  onChoose,
  nameOf,
}: {
  day: BackupDay;
  chosen: string;
  onChoose: (id: string) => void;
  nameOf: (id: string) => string;
}) {
  const t = useT();
  const isOneDay = new Set(day.backups.map((backup) => dayKey(backup.createdAt))).size === 1;
  const when = (backup: BackupInfo) =>
    isOneDay ? formatWith(backup.createdAt, { timeStyle: "short" }) : formatDate(backup.createdAt);
  const current = day.backups.find((backup) => backup.id === chosen);
  return (
    <DropdownMenu
      label={t.rubrics.backups.sameDay}
      placement="bottom end"
      trigger={<Button icon={listIcon(ChevronDown)}>{current ? when(current) : t.rubrics.backups.sameDay}</Button>}
    >
      <DropdownMenu.Section
        title={t.rubrics.backups.sameDay}
        selectionMode="single"
        selectedKeys={[chosen]}
        onSelectionChange={(keys) => {
          const [id] = [...keys];
          if (typeof id === "string") onChoose(id);
        }}
      >
        {day.backups.map((backup) => (
          <DropdownMenu.Item
            key={backup.id}
            id={backup.id}
            label={`${when(backup)} · ${markOf(t, backup, nameOf) ?? t.rubrics.backups.daily}`}
            onAction={() => onChoose(backup.id)}
          />
        ))}
      </DropdownMenu.Section>
    </DropdownMenu>
  );
}

/** Dernier dossier d’un chemin : le nom que l’on reconnaît, sans le chemin complet. */
function folderName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

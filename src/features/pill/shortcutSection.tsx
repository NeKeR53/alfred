/**
 * Réglages › Raccourcis, colonne « Partout sur l’ordinateur » (AP-34) : les raccourcis globaux de la pastille, pris par le système
 * dès qu’ils sont changés. Tous se lisent en une commande ; la dernière valeur connue s’affiche d’abord. Pendant la
 * saisie des touches, le cœur les rend au système : sinon la combinaison pressée lancerait son action.
 */
import { AudioLines, Bot, Mic, PenLine, Video } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { Alert, type SettingsSection, Stack } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { useLastKnown } from "../../shell/lastKnown";
import {
  PILL_SHORTCUT_IDS,
  type PillShortcutId,
  type PillShortcuts,
  pausePillShortcuts,
  readPillShortcuts,
  savePillShortcut,
} from "./core";

export function usePillShortcuts() {
  const [shortcuts, setShortcuts] = useLastKnown<PillShortcuts | undefined>("pastille-raccourcis", undefined);
  const [error, setError] = useState<string>();

  const load = async () => {
    try {
      setShortcuts(await readPillShortcuts());
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: lu une fois à l’ouverture de la rubrique ; « Réessayer » relit.
  useEffect(() => {
    void load();
  }, []);

  /**
   * Pose plusieurs raccourcis. Une touche peut passer d’une action à l’autre : toutes se libèrent d’abord, car le cœur
   * refuse une touche déjà prise. Une action qui refuse n’arrête pas les autres ; la première raison est rejetée à la fin.
   */
  const movePillShortcuts = async (keys: PillKeys) => {
    const ids = PILL_SHORTCUT_IDS.filter((id) => keys[id] !== undefined);
    const failures: unknown[] = [];
    const write = async (id: PillShortcutId, value: string) => {
      await savePillShortcut(id, value).then(setShortcuts, (failure: unknown) => failures.push(failure));
    };
    for (const id of ids) await write(id, "");
    for (const id of ids) if (keys[id]) await write(id, keys[id]);
    if (failures.length) throw failures[0];
  };

  /** Rejette si le cœur refuse : le raccourci affiché revient alors à sa valeur. */
  const save = async (id: PillShortcutId, keys: string | null) => {
    setShortcuts(await savePillShortcut(id, keys ?? ""));
  };

  return { shortcuts, error, reload: load, save, move: movePillShortcuts };
}

/** Raccourcis à poser d’un coup : ceux d’origine, ou ceux d’avant. */
export type PillKeys = Partial<Record<PillShortcutId, string>>;

/** Les raccourcis qui ne sont pas ceux d’origine. */
export const changedPillShortcuts = (shortcuts: PillShortcuts | undefined): PillShortcutId[] =>
  shortcuts ? PILL_SHORTCUT_IDS.filter((id) => shortcuts[id].shortcut !== shortcuts[id].default) : [];

/** L’action de la pastille qui a déjà cette combinaison, autre que `id` (`null` : toutes). */
export function pillShortcutOwner(
  keys: string,
  id: PillShortcutId | null,
  shortcuts: PillShortcuts | undefined,
): string | undefined {
  const other = PILL_SHORTCUT_IDS.find((known) => known !== id && shortcuts?.[known].shortcut === keys);
  return other ? messages().pill.shortcuts.actions[other] : undefined;
}

const ICONS: Record<PillShortcutId, ReactNode> = {
  pill: <Mic aria-hidden="true" />,
  dictate: <Mic aria-hidden="true" />,
  write: <PenLine aria-hidden="true" />,
  live: <AudioLines aria-hidden="true" />,
  bar: <Bot aria-hidden="true" />,
  meeting: <Video aria-hidden="true" />,
};

const onRecordingChange = (recording: boolean) => {
  // La saisie reste possible : au pire, une combinaison déjà active lance son action.
  void pausePillShortcuts(recording).catch((error: unknown) =>
    console.warn("Raccourcis de la pastille non suspendus :", error),
  );
};

/** `appOwner` : l’action de la fenêtre d’Alfred qui a déjà la combinaison. */
export function usePillShortcutSection(
  { shortcuts, error, reload, save }: ReturnType<typeof usePillShortcuts>,
  appOwner: (keys: string) => string | undefined,
): SettingsSection {
  const t = useT();
  const p = t.pill.shortcuts;
  // Chaque refus du système se dit : aucun ne cache l’autre.
  const refused = PILL_SHORTCUT_IDS.filter((id) => shortcuts?.[id].error);
  return {
    id: "pillShortcuts",
    title: p.title,
    hint: p.hint,
    width: "half",
    settings: PILL_SHORTCUT_IDS.map((id) => {
      const status = shortcuts?.[id];
      return {
        id: `pill-${id}`,
        type: "shortcut" as const,
        label: p.actions[id],
        icon: ICONS[id],
        value: status?.shortcut || null,
        ...(status ? { defaultValue: status.default || null } : {}),
        isDisabled: !status,
        isGlobal: true,
        onRecordingChange,
        usedBy: (keys: string) => pillShortcutOwner(keys, id, shortcuts) ?? appOwner(keys),
        onChange: (keys: string | null) => save(id, keys),
      };
    }),
    content: error ? (
      <Alert tone="danger" title={p.notRead} action={{ label: t.common.retry, onPress: () => void reload() }}>
        {error}
      </Alert>
    ) : refused.length ? (
      <Stack gap={8}>
        {refused.map((id) => (
          <Alert key={id} tone="warning" title={p.notActive(p.actions[id])}>
            {shortcuts?.[id].error}
          </Alert>
        ))}
      </Stack>
    ) : undefined,
  };
}

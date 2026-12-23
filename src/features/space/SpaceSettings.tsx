/**
 * Réglages › Espaces : les espaces de travail de l’utilisateur, dessinés en dossiers. Et « Derniers changements » de
 * Réglages › Atelier : les versions de `alfred.json` dans l’historique git.
 */
import { Folder, FolderOpen, History, Plus, Trash2, Undo2 } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  Alert,
  Button,
  EmptyState,
  type FolderCard,
  FolderCards,
  IconButton,
  Modal,
  type SettingsSection,
  Skeleton,
  SkeletonGroup,
  Table,
  type TableColumn,
  useConfirm,
} from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import { formatNumber, formatDate as formatWith } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import type { Commit } from "../../lib/types";
import { onCoreCatchUp } from "../../shell/coreLag";
import { listIcon } from "../../shell/icons";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import type { RubricView } from "../../shell/types";
import { moduleHue, moduleTile } from "../modules/moduleTile";
import { parentName, spaceList, useSpaceActions } from "./spaceActions";

export interface Grant {
  /** `page:module/page`, `function:module/fonction` ou `function:module/*`. */
  subject: string;
  /** `client:<id>` ou `function:<module/fonction>`. */
  resource: string;
  grantedAt: string;
}

function formatDate(iso: string): string {
  return formatWith(iso, { dateStyle: "medium", timeStyle: "short" });
}

/**
 * Charge une liste au montage et la relit sur demande ; garde la dernière liste en cas d’échec de relecture. `space`
 * est le chemin de l’espace ouvert : rien n’est lu sans lui, et tout se relit quand il change.
 */
export function useList<Item>(
  command: string,
  args: Record<string, unknown>,
  events: string[],
  space: string | undefined,
) {
  const [items, setItems] = useLastKnown<Item[] | undefined>(`liste/${command}/${JSON.stringify(args)}`, undefined);
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(true);
  const key = JSON.stringify(args);
  const eventKey = events.join(",");

  // Une réponse plus ancienne que celle affichée, ou d’un autre espace, ne la remplace pas.
  const asked = useRef(0);
  const applied = useRef(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `space` relance la lecture quand l’espace change.
  const load = useCallback(async () => {
    const request = ++asked.current;
    setLoading(true);
    await invoke<Item[]>(command, JSON.parse(key)).then(
      (next) => {
        if (request < applied.current) return;
        applied.current = request;
        setItems(next);
        setError(undefined);
      },
      (failure) => {
        if (request < applied.current) return;
        applied.current = request;
        setError(errorMessage(failure));
      },
    );
    if (request === asked.current) setLoading(false);
  }, [command, key, space, setItems]);

  useEffect(() => {
    if (!space) return;
    applied.current = asked.current + 1;
    asked.current = applied.current;
    void load();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stops = eventKey
      .split(",")
      .filter(Boolean)
      .map((name) =>
        onNativeEvent(name, () => {
          clearTimeout(timer);
          timer = setTimeout(() => void load(), 250);
        }),
      );
    stops.push(onCoreCatchUp(load));
    return () => {
      clearTimeout(timer);
      for (const stop of stops) stop();
    };
  }, [load, eventKey, space]);

  return { items, error, loading, reload: load };
}

/** Squelette d’une section en cours de chargement. */
export function LoadingRows({ label, rows = 2 }: { label: string; rows?: number }) {
  return (
    <SkeletonGroup label={label}>
      {Array.from({ length: rows }, (_, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: des formes identiques, sans identité propre.
        <Skeleton key={index} />
      ))}
    </SkeletonGroup>
  );
}

/** Cinq tuiles tiennent dans un dossier dessiné. */
const SHOWN_MODULES = 5;

/**
 * Rubrique « Espaces » : un dossier par espace connu, l’ouvert d’abord, avec ses modules. Un clic l’ouvre ; son nom se
 * change sur place. Le contenu d’un espace fermé n’est pas lu : son dossier est vide.
 *
 * Chargement : la liste est en mémoire dès le démarrage ; aucune requête, donc rien à attendre d’un disque muet.
 */
export function useSpacesRubric(): RubricView {
  const t = useT();
  const r = t.rubrics.spaces;
  const snapshot = useShell((state) => state.snapshot);
  const recent = useShell((state) => state.recentSpaces);
  const actions = useSpaceActions();
  const spaces = spaceList(recent, snapshot);

  const reveal = (path: string) =>
    void invoke("files.reveal", { path }).catch((failure) =>
      notify({ title: t.space.folderNotShown, description: errorMessage(failure), tone: "error" }),
    );

  const folders = spaces.map((space): FolderCard => {
    const isCurrent = space.path === snapshot?.path;
    return {
      id: space.path,
      label: space.name,
      detail: parentName(space.path),
      hue: moduleHue(space.path),
      isCurrent,
      contents: isCurrent
        ? snapshot.modules
            .filter((module) => !module.hidden)
            .slice(0, SHOWN_MODULES)
            .map((module) => ({
              id: module.id,
              label: module.name || module.id,
              ...moduleTile(module.id, snapshot.sections),
            }))
        : [],
      onOpen: () => {
        if (!isCurrent && !actions.busy) void actions.open(space.path, undefined, true);
      },
      onRename: (name) => actions.rename(space, name),
      actions: (
        <>
          {isCurrent ? (
            <Button aria-label={r.closeNamed(space.name)} isDisabled={actions.busy} onPress={actions.close}>
              {t.common.close}
            </Button>
          ) : (
            <Button
              aria-label={r.openNamed(space.name)}
              isDisabled={actions.busy}
              onPress={() => void actions.open(space.path, undefined, true)}
            >
              {t.space.open}
            </Button>
          )}
          <IconButton icon={listIcon(Folder)} label={r.showFolder(space.name)} onPress={() => reveal(space.path)} />
          {/* La confirmation, avec la case « corbeille », est celle de `remove`. */}
          {isCurrent ? null : (
            <IconButton
              icon={listIcon(Trash2)}
              label={r.remove(space.name)}
              isDisabled={actions.busy}
              onPress={() => actions.remove(space)}
            />
          )}
        </>
      ),
    };
  });
  // L’espace ouvert d’abord ; les autres gardent l’ordre des dernières ouvertures.
  folders.sort((a, b) => Number(b.isCurrent) - Number(a.isCurrent));

  return {
    actions: [
      {
        id: "open-other",
        label: r.openFolder,
        icon: listIcon(FolderOpen),
        isDisabled: actions.busy,
        onPress: actions.openOther,
      },
      {
        id: "create",
        label: r.create,
        icon: listIcon(Plus),
        primary: true,
        isDisabled: actions.busy,
        onPress: actions.create,
      },
    ],
    sections: [
      {
        id: "spaces",
        content: (
          <>
            {folders.length ? (
              <FolderCards label={r.yours} folders={folders} />
            ) : snapshot === undefined ? (
              <LoadingRows label={t.space.loadingSection(r.yours)} />
            ) : (
              <EmptyState icon={<FolderOpen aria-hidden="true" />} title={r.none} />
            )}
            {actions.elements}
          </>
        ),
      },
    ],
  };
}

export { useAppearanceSections } from "./AppearanceSettings";

/** Dernières modifications montrées dans la rubrique ; le reste s’ouvre avec « Tout voir ». */
const RECENT = 5;

const count = (value: number) => formatNumber(value);

type CommitRow = Commit & { when: string; files_: string };

function historyColumns(t: AlfredMessages): TableColumn[] {
  return [
    // Toutes les colonnes se règlent, la première comprise : la dernière prend la place restante (Table, D-530).
    { id: "message", label: t.space.historyColumns.message, width: 460 },
    { id: "when", label: t.space.historyColumns.when, width: 170 },
    { id: "files_", label: t.space.historyColumns.files, width: 90, align: "end", grow: true },
  ];
}

/** Fichier des réglages de l’espace, tel que git le connaît. */
const SETTINGS_FILE = "alfred.json";

/**
 * Historique des réglages : les commits de l’utilisateur qui ont touché alfred.json, lus dans son dépôt git sans rien
 * y écrire. « Revenir à la version d’avant » remet le contenu d’avant un commit dans le fichier, sans commit.
 */
export function useHistorySection(): SettingsSection {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const history = useList<Commit>(
    "space.history",
    { limit: 50, path: SETTINGS_FILE },
    ["space:changed"],
    snapshot?.path,
  );
  const confirm = useConfirm();
  const [all, setAll] = useState(false);
  const items = history.items ?? [];

  const confirmation = (commit: Commit) => ({
    title: t.space.undoTitle(commit.message),
    message: t.space.undoMessage(SETTINGS_FILE),
    confirmLabel: t.space.undoConfirm,
  });

  const undo = async (commit: Commit) => {
    try {
      await invoke("space.restoreFile", { commit: commit.id, path: SETTINGS_FILE });
      notify({ title: t.space.undone, description: commit.message, tone: "success" });
      await history.reload();
      await useShell.getState().refresh();
    } catch (failure) {
      notify({ title: t.space.notUndone, description: errorMessage(failure), tone: "error" });
    }
  };

  const rows: CommitRow[] = items.map((commit) => ({
    ...commit,
    when: formatDate(commit.date),
    files_: count(commit.files.length),
  }));

  return {
    id: "history",
    title: t.rubrics.workshop.changes,
    hint: t.space.historyDescription(SETTINGS_FILE),
    // « Tout voir » n’existe qu’au-delà des derniers commits : sans action, la barre d’actions n’est pas montée.
    actions:
      items.length > RECENT
        ? [
            {
              id: "all",
              label: t.common.seeAll(count(items.length)),
              icon: listIcon(History),
              onPress: () => setAll(true),
            },
          ]
        : undefined,
    emptyMessage: history.items && !history.error ? t.space.historyEmpty : undefined,
    settings: items.slice(0, RECENT).map((commit) => ({
      id: commit.id,
      type: "item" as const,
      label: commit.message,
      icon: listIcon(History),
      status: { text: formatDate(commit.date) },
      actions: [
        {
          id: "undo",
          label: t.rubrics.workshop.undo,
          icon: listIcon(Undo2),
          primary: true,
          confirm: confirmation(commit),
          onPress: () => undo(commit),
        },
      ],
    })),
    // Sans rien à montrer, pas de contenu : la section dit alors qu’elle est vide.
    content:
      history.error || history.items === undefined || all ? (
        <>
          {history.error ? (
            <Alert announce tone="danger" title={t.space.historyError}>
              {history.error}
            </Alert>
          ) : history.items === undefined ? (
            <LoadingRows label={t.space.historyLoading} rows={3} />
          ) : null}
          {/* Fermée, la modale n’est pas montée (AGENTS.md, « Montage »). */}
          {all ? (
            <Modal
              isOpen
              onOpenChange={setAll}
              size="lg"
              // Le tableau touche les bords de la modale (D-638).
              bodyPadding="none"
              title={t.space.historyTitle}
              description={t.space.historyModalDescription(SETTINGS_FILE)}
            >
              <Table
                label={t.space.historyTitle}
                headers="hidden"
                columns={historyColumns(t)}
                rows={rows}
                density="compact"
                rowActions={(commit) => [
                  {
                    icon: listIcon(Undo2),
                    label: t.space.undoNamed(commit.message),
                    onPress: () =>
                      void confirm(confirmation(commit)).then((accepted) => (accepted ? undo(commit) : undefined)),
                  },
                ]}
              />
            </Modal>
          ) : null}
        </>
      ) : undefined,
  };
}

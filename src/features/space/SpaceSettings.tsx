/**
 * Rubriques « Espaces de travail » et « Historique des réglages » des Réglages, décrites par données pour
 * `SettingsPage` de Socle (îlots, 3.11) : les espaces de travail de l’utilisateur, puis, sous « Avancé », les
 * versions de `alfred.json` dans l’historique git.
 */
import { ArrowRightLeft, Folder, FolderOpen, FolderSearch, History, Pencil, Plus, Undo2, type X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  Alert,
  EmptyState,
  Modal,
  type SettingsSection,
  Skeleton,
  SkeletonGroup,
  Table,
  type TableColumn,
  useConfirm,
} from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { formatNumber, formatDate as formatWith } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import type { Commit, ResolvedPage, Snapshot } from "../../lib/types";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import type { RubricView } from "../../shell/types";
import { startWelcome } from "../../shell/welcome/store";
import { spaceList, useSpaceActions } from "./spaceActions";

export interface Grant {
  /** `page:module/page`, `function:module/fonction` ou `function:module/*`. */
  subject: string;
  /** `client:<id>` ou `function:<module/fonction>`. */
  resource: string;
  grantedAt: string;
}

const icon = (Icon: typeof X) => <Icon size={16} aria-hidden="true" />;

function formatDate(iso: string): string {
  return formatWith(iso, { dateStyle: "medium", timeStyle: "short" });
}

/** Nom du gestionnaire de fichiers du système, pour le libellé de l’action. */
function fileManager(t: AlfredMessages, platform: string | undefined): string {
  if (platform === "macos") return t.space.fileManager.macos;
  if (platform === "windows") return t.space.fileManager.windows;
  return t.space.fileManager.other;
}

function allPages(snapshot: Snapshot): ResolvedPage[] {
  const pages = [...snapshot.sections.flatMap((section) => section.pages), ...snapshot.settingsPages];
  return [...pages, ...pages.flatMap((page) => (page.panel ? [page.panel] : []))];
}

function moduleName(snapshot: Snapshot | null | undefined, id: string): string {
  return snapshot?.modules.find((module) => module.id === id)?.name ?? id;
}

/** Rend lisible le demandeur d’un accès : une page (ou son panneau) ou les fonctions d’un module. */
export function describeSubject(subject: string, snapshot: Snapshot | null | undefined): string {
  const t = messages().space;
  const [kind, ...rest] = subject.split(":");
  const reference = rest.join(":");
  const [module, item] = reference.split("/");
  if (kind === "page") {
    const page = snapshot ? allPages(snapshot).find((candidate) => candidate.reference === reference) : undefined;
    return t.page(page?.title ?? item ?? reference, moduleName(snapshot, module));
  }
  if (kind === "function") {
    if (!item || item === "*") return t.moduleFunctions(moduleName(snapshot, module));
    return t.moduleFunction(item, moduleName(snapshot, module));
  }
  return subject;
}

/** Rend lisible la ressource accordée : un client ou une fonction d’un autre module. */
export function describeResource(resource: string, snapshot: Snapshot | null | undefined): string {
  const t = messages().space;
  const [kind, ...rest] = resource.split(":");
  const reference = rest.join(":");
  if (kind === "client") {
    const client = snapshot?.modules
      .flatMap((module) => module.clients)
      .find((candidate) => candidate.id === reference);
    return t.client(client?.label ?? reference);
  }
  if (kind === "function") {
    const [module, item] = reference.split("/");
    return t.moduleFunction(item ?? reference, moduleName(snapshot, module));
  }
  if (kind === "command") return t.program(reference);
  if (kind === "event") {
    const [module, item] = reference.split("/");
    return t.moduleEvent(item ?? reference, moduleName(snapshot, module));
  }
  return resource;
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

/** « Ouvert le 17 novembre 2026 à 21:58 » ; rien quand la date manque. */
function openedLabel(t: AlfredMessages, iso: string): string | null {
  const date = new Date(iso);
  return iso && !Number.isNaN(date.getTime())
    ? t.space.openedOn(formatWith(date, { dateStyle: "long", timeStyle: "short" }))
    : null;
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

/**
 * Tous les espaces de travail de l’utilisateur, l’ouvert marqué : l’ouvrir, le renommer, l’afficher dans le
 * gestionnaire de fichiers, le supprimer (de la liste, et à la corbeille si on le coche). En tête, ouvrir un autre
 * dossier ou créer un espace. Le chemin complet ne s’affiche pas : « Afficher dans le Finder » y mène.
 */
function useSpacesSections(snapshot: Snapshot | null): SettingsSection[] {
  const t = useT();
  const r = t.rubrics.spaces;
  const recent = useShell((state) => state.recentSpaces);
  const platform = useShell((state) => state.info?.platform);
  const closeSpace = useShell((state) => state.closeSpace);
  const actions = useSpaceActions();
  const spaces = snapshot ? spaceList(recent, snapshot) : [];

  const reveal = async (path: string) => {
    try {
      await invoke("files.reveal", { path });
    } catch (failure) {
      notify({ title: t.space.folderNotShown, description: errorMessage(failure), tone: "error" });
    }
  };

  const close = async () => {
    try {
      await closeSpace();
    } catch (failure) {
      notify({ title: t.space.notClosed, description: errorMessage(failure), tone: "error" });
    }
  };

  return [
    {
      id: "spaces",
      title: r.yours,
      statusColumn: true,
      actions: [
        {
          id: "open-other",
          label: t.space.openOther,
          icon: icon(FolderOpen),
          isDisabled: actions.busy,
          onPress: actions.openOther,
        },
        {
          id: "create",
          label: t.space.create,
          icon: icon(Plus),
          primary: true,
          isDisabled: actions.busy,
          onPress: actions.create,
        },
      ],
      settings: spaces.map((space) => {
        const current = space.path === snapshot?.path;
        const opened = current ? null : openedLabel(t, space.openedAt);
        return {
          id: `space:${space.path}`,
          type: "item" as const,
          label: space.name,
          description: opened ?? undefined,
          icon: icon(Folder),
          hue: current ? ("blue" as const) : ("steel" as const),
          tags: current ? [{ label: t.space.opened, tone: "success" as const }] : undefined,
          actions: [
            {
              id: "open",
              label: t.space.open,
              icon: icon(ArrowRightLeft),
              isHidden: current,
              isDisabled: actions.busy,
              onPress: () => actions.open(space.path, undefined, true),
            },
            { id: "rename", label: t.space.rename, icon: icon(Pencil), onPress: () => actions.rename(space) },
            {
              id: "reveal",
              label: t.space.revealIn(fileManager(t, platform)),
              icon: icon(FolderSearch),
              onPress: () => reveal(space.path),
            },
            // La confirmation, avec la case « corbeille », est celle de `remove`.
            { id: "remove", label: t.space.remove, isDisabled: actions.busy, onPress: () => actions.remove(space) },
          ],
        };
      }),
      content: actions.elements,
    },
    {
      id: "leave",
      title: r.leave,
      settings: [
        {
          id: "close",
          type: "action",
          label: t.space.close,
          description: t.space.closeDescription,
          action: {
            id: "close",
            label: r.closeNamed(snapshot?.name ?? ""),
            isDisabled: actions.busy,
            confirm: {
              title: t.space.closeTitle(snapshot?.name ?? ""),
              message: t.space.closeMessage,
              confirmLabel: t.space.close,
            },
            onPress: close,
          },
        },
        {
          id: "welcome",
          type: "action",
          label: r.welcome,
          description: r.welcomeDescription,
          action: { id: "welcome", label: r.welcome, onPress: () => startWelcome(true) },
        },
      ],
    },
  ];
}

/** L’interface d’abord (CLAUDE.md) : sans réponse du cœur, chaque section garde son titre et attend l’espace. */
function waitingForSpace(t: AlfredMessages, sections: SettingsSection[]): SettingsSection[] {
  return sections
    .filter((section) => section.title)
    .map((section) => ({
      id: section.id,
      title: section.title,
      content: <LoadingRows label={t.space.loadingSection(section.title ?? "")} rows={2} />,
    }));
}

const noSpace = (t: AlfredMessages): SettingsSection => ({
  id: "none",
  content: <EmptyState title={t.space.noSpace} description={t.space.noSpaceHint} />,
});

/** Rubrique « Espaces de travail » : la liste, puis fermer l’espace ou revoir l’accueil ; l’état dit l’ouvert. */
export function useSpacesRubric(): RubricView {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const sections = useSpacesSections(snapshot ?? null);
  if (snapshot === undefined) return { sections: waitingForSpace(t, sections) };
  if (snapshot === null) return { sections: [noSpace(t)], status: { label: t.rubrics.status.noSpace } };
  return { sections, status: { label: t.rubrics.status.spaceOpen(snapshot.name), tone: "success" } };
}

export { useAppearanceSections } from "./AppearanceSettings";

/** Dernières modifications montrées dans la rubrique ; le reste s’ouvre avec « Tout voir ». */
const RECENT = 5;

const count = (value: number) => formatNumber(value);

function commitDescription(t: AlfredMessages, commit: Commit) {
  return `${formatDate(commit.date)} · ${t.space.files(count(commit.files.length), commit.files.length)}`;
}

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
function useHistorySection(snapshot: Snapshot | null): SettingsSection {
  const t = useT();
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
    title: t.space.historyTitle,
    hint: t.space.historyDescription(SETTINGS_FILE),
    // « Tout voir » n’existe qu’au-delà des derniers commits : sans action, la barre d’actions n’est pas montée.
    actions:
      items.length > RECENT
        ? [
            {
              id: "all",
              label: t.common.seeAll(count(items.length)),
              icon: icon(History),
              onPress: () => setAll(true),
            },
          ]
        : undefined,
    emptyMessage: history.items && !history.error ? t.space.historyEmpty : undefined,
    settings: items.slice(0, RECENT).map((commit) => ({
      id: commit.id,
      type: "item" as const,
      label: commit.message,
      description: commitDescription(t, commit),
      actions: [
        {
          id: "undo",
          label: t.space.undo,
          icon: icon(Undo2),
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
                    icon: icon(Undo2),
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

/** Rubrique « Historique des réglages » (Avancé) : les versions de `alfred.json` dans l’historique git. */
export function useHistoryRubric(): SettingsSection[] {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const history = useHistorySection(snapshot ?? null);
  if (snapshot === undefined) return waitingForSpace(t, [history]);
  if (snapshot === null) return [noSpace(t)];
  return [history];
}

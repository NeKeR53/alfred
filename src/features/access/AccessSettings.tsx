/**
 * Rubrique « Accès » des Réglages : tout ce que l’utilisateur a permis, en un lieu. Les accès accordés (une page ou une
 * fonction qui utilise le client ou la fonction d’un autre module) et les dossiers du poste accordés aux modules.
 * Chaque liste se relit seule à l’événement du cœur (`grants:changed`, `folders:*`), sans bouton « Actualiser ».
 */
import { FolderX, ShieldOff } from "lucide-react";
import { Alert, EmptyState, type SettingsSection, Table, type TableColumn, useConfirm } from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import { localDateTime } from "../../i18n/format";
import { invoke } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import type { GrantedFolder } from "../modules/store";
import { describeResource, describeSubject, type Grant, LoadingRows, useList } from "../space/SpaceSettings";

const icon = (Icon: typeof FolderX) => <Icon size={16} aria-hidden="true" />;

const dateFormat = localDateTime({ dateStyle: "medium" });

function formatDate(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : dateFormat.format(date);
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Événements qui changent les accès : accord donné ou retiré, module installé ou retiré. */
const GRANT_EVENTS = ["grants:changed", "space:changed"];
const FOLDER_EVENTS = ["folders:granted", "folders:revoked", "space:changed"];

type GrantRow = Grant & { id: string; who: string; what: string; access: string; since: string };

/**
 * La première colonne nomme l’accès en entier (qui, puis à quoi) : `Table` en fait le titre de la ligne, repris par
 * l’action « Retirer l’accès » (Table.md). Deux accès d’une même page à deux clients ont ainsi deux noms distincts.
 */
function grantColumns(t: AlfredMessages): TableColumn[] {
  return [
    // Toutes les colonnes se règlent, la première comprise : la dernière prend la place restante (Table, D-530).
    { id: "access", label: t.access.columns.access, sortable: true, width: 480 },
    { id: "since", label: t.access.columns.since, width: 150, grow: true },
  ];
}

function useGrantsSection(snapshot: Snapshot | null): SettingsSection {
  const grants = useList<Grant>("grants.list", {}, GRANT_EVENTS, snapshot?.path);
  const confirm = useConfirm();
  const t = useT();

  // Pas de relecture ici : `grants:changed` la déclenche.
  const revoke = async (grant: GrantRow) => {
    const accepted = await confirm({
      title: t.access.revokeTitle(grant.who, grant.what),
      message: t.access.revokeMessage,
      confirmLabel: t.access.revokeConfirm,
      tone: "danger",
    });
    if (!accepted) return;
    try {
      await invoke("grants.revoke", { subject: grant.subject, resource: grant.resource });
      notify({ title: t.access.revoked, description: `${grant.who} → ${grant.what}`, tone: "success" });
    } catch (failure) {
      notify({ title: t.access.notRevoked, description: errorMessage(failure), tone: "error" });
    }
  };

  const rows: GrantRow[] = (grants.items ?? [])
    .map((grant) => ({
      ...grant,
      id: `${grant.subject}|${grant.resource}`,
      who: describeSubject(grant.subject, snapshot),
      what: describeResource(grant.resource, snapshot),
      since: formatDate(grant.grantedAt),
    }))
    .map((row) => ({ ...row, access: `${row.who} · ${row.what}` }));
  const table = (
    <Table
      label={t.access.grantsTitle}
      columns={grantColumns(t)}
      rows={rows}
      density="compact"
      isLoading={grants.loading}
      rowActions={(grant) => [{ icon: icon(ShieldOff), label: t.access.revoke, onPress: () => void revoke(grant) }]}
    />
  );

  return {
    id: "grants",
    title: t.access.grantsTitle,
    description: t.access.grantsDescription,
    // Le tableau touche les bords de la rubrique ; l’alerte et l’état vide gardent la marge (D-668).
    joined: true,
    // Une relecture en échec garde les accès déjà lus, et le dit.
    content: grants.error ? (
      <>
        <Alert announce tone="danger" title={t.access.grantsReadFailed}>
          {grants.error}
        </Alert>
        {rows.length > 0 ? table : null}
      </>
    ) : grants.items === undefined ? (
      <LoadingRows label={t.access.grantsLoading} />
    ) : rows.length === 0 ? (
      <EmptyState size="compact" title={t.access.grantsEmptyTitle} description={t.access.grantsEmptyDescription} />
    ) : (
      table
    ),
  };
}

type SpaceFolder = GrantedFolder & { module: string };

/** Dossiers du poste accordés aux modules de l’espace ouvert, tous modules confondus. */
function useFoldersSection(snapshot: Snapshot | null): SettingsSection {
  const folders = useList<SpaceFolder>("folders.listAll", {}, FOLDER_EVENTS, snapshot?.path);
  const t = useT();
  const moduleName = (id: string) => snapshot?.modules.find((module) => module.id === id)?.name || id;

  // Pas de relecture ici : `folders:revoked` la déclenche.
  const revoke = async (folder: SpaceFolder) => {
    try {
      await invoke("folders.revoke", { module: folder.module, folder: folder.id });
    } catch (failure) {
      notify({ title: t.access.notRevoked, description: errorMessage(failure), tone: "error" });
    }
  };

  const base = {
    id: "folders",
    title: t.access.foldersTitle,
    description: t.access.foldersDescription,
  };
  const failure = folders.error ? (
    <Alert announce tone="danger" title={t.access.foldersReadFailed}>
      {folders.error}
    </Alert>
  ) : undefined;
  // Sans aucune lecture réussie, l’échec seul ; sinon la dernière liste reste, sous l’échec.
  if (failure && !folders.items?.length) return { ...base, content: failure };
  if (folders.items === undefined) return { ...base, content: <LoadingRows label={t.access.foldersLoading} /> };
  return {
    ...base,
    content: failure,
    emptyMessage: t.access.foldersEmpty,
    settings: folders.items.map((folder) => {
      const owner = moduleName(folder.module);
      return {
        type: "item",
        id: `${folder.module}/${folder.id}`,
        label: folder.label,
        description: t.access.folderDescription(
          folder.path,
          owner,
          folder.grantedBy === "agent",
          formatDate(folder.grantedAt),
        ),
        actions: [
          {
            id: "revoke",
            label: t.access.revokeFolder(folder.label),
            icon: icon(FolderX),
            danger: true,
            confirm: {
              title: t.access.revokeFolderTitle(folder.label),
              message: t.access.revokeFolderMessage(owner, folder.path),
              confirmLabel: t.access.revoke,
            },
            onPress: () => revoke(folder),
          },
        ],
      };
    }),
  };
}

/** Rubrique « Accès ». Sans espace ouvert, une seule section le dit. */
export function useAccessSections(): SettingsSection[] {
  const snapshot = useShell((state) => state.snapshot);
  const t = useT();
  const sections = [useGrantsSection(snapshot ?? null), useFoldersSection(snapshot ?? null)];
  if (snapshot === null)
    return [
      {
        id: "none",
        content: <EmptyState title={t.access.noSpaceTitle} description={t.access.noSpaceDescription} />,
      },
    ];
  return sections;
}

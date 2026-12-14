/**
 * Rubrique « Accès » des Réglages : tout ce que l’utilisateur a permis, en un lieu. Les accès accordés (une page ou une
 * fonction qui utilise le client ou la fonction d’un autre module) et les dossiers du poste accordés aux modules.
 * Chaque liste se relit seule à l’événement du cœur (`grants:changed`, `folders:*`), sans bouton « Actualiser ».
 */
import { FolderX, ShieldOff } from "lucide-react";
import { Alert, EmptyState, type SettingsSection, Table, type TableColumn, useConfirm } from "socle-ui";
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
const GRANT_COLUMNS: TableColumn[] = [
  { id: "access", label: "Accès", sortable: true },
  { id: "since", label: "Depuis", width: 150 },
];

function useGrantsSection(snapshot: Snapshot | null): SettingsSection {
  const grants = useList<Grant>("grants.list", {}, GRANT_EVENTS, snapshot?.path);
  const confirm = useConfirm();

  // Pas de relecture ici : `grants:changed` la déclenche.
  const revoke = async (grant: GrantRow) => {
    const accepted = await confirm({
      title: `Retirer l’accès de ${grant.who} à ${grant.what} ?`,
      message: "Au prochain usage, Alfred vous redemandera votre accord avant de laisser faire.",
      confirmLabel: "Retirer",
      tone: "danger",
    });
    if (!accepted) return;
    try {
      await invoke("grants.revoke", { subject: grant.subject, resource: grant.resource });
      notify({ title: "Accès retiré", description: `${grant.who} → ${grant.what}`, tone: "success" });
    } catch (failure) {
      notify({ title: "L’accès n’a pas été retiré", description: errorMessage(failure), tone: "error" });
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
      label="Accès accordés"
      columns={GRANT_COLUMNS}
      rows={rows}
      density="compact"
      isLoading={grants.loading}
      rowActions={(grant) => [{ icon: icon(ShieldOff), label: "Retirer l’accès", onPress: () => void revoke(grant) }]}
    />
  );

  return {
    id: "grants",
    title: "Accès accordés",
    description:
      "Quand une page ou une fonction veut utiliser un client ou la fonction d’un autre module, Alfred vous demande votre accord une fois, puis s’en souvient.",
    // Une relecture en échec garde les accès déjà lus, et le dit.
    content: grants.error ? (
      <>
        <Alert announce tone="danger" title="Les accès accordés n’ont pas pu être lus">
          {grants.error}
        </Alert>
        {rows.length > 0 ? table : null}
      </>
    ) : grants.items === undefined ? (
      <LoadingRows label="Chargement des accès…" />
    ) : rows.length === 0 ? (
      <EmptyState
        size="compact"
        title="Aucun accès accordé"
        description="Aucune page n’a encore demandé d’accès à un client ou à une fonction d’un autre module."
      />
    ) : (
      table
    ),
  };
}

type SpaceFolder = GrantedFolder & { module: string };

/** Dossiers du poste accordés aux modules de l’espace ouvert, tous modules confondus. */
function useFoldersSection(snapshot: Snapshot | null): SettingsSection {
  const folders = useList<SpaceFolder>("folders.listAll", {}, FOLDER_EVENTS, snapshot?.path);
  const moduleName = (id: string) => snapshot?.modules.find((module) => module.id === id)?.name || id;

  // Pas de relecture ici : `folders:revoked` la déclenche.
  const revoke = async (folder: SpaceFolder) => {
    try {
      await invoke("folders.revoke", { module: folder.module, folder: folder.id });
    } catch (failure) {
      notify({ title: "L’accès n’a pas été retiré", description: errorMessage(failure), tone: "error" });
    }
  };

  const base = {
    id: "folders",
    title: "Dossiers du poste",
    description:
      "Dossiers de votre ordinateur que les modules peuvent lire, modifier et gérer avec Git. Un accès se retire ici ou dans la fiche du module.",
  };
  const failure = folders.error ? (
    <Alert announce tone="danger" title="Les dossiers n’ont pas pu être lus">
      {folders.error}
    </Alert>
  ) : undefined;
  // Sans aucune lecture réussie, l’échec seul ; sinon la dernière liste reste, sous l’échec.
  if (failure && !folders.items?.length) return { ...base, content: failure };
  if (folders.items === undefined) return { ...base, content: <LoadingRows label="Chargement des dossiers…" /> };
  return {
    ...base,
    content: failure,
    emptyMessage: "Aucun dossier du poste n’est accordé à un module.",
    settings: folders.items.map((folder) => {
      const owner = moduleName(folder.module);
      return {
        type: "item",
        id: `${folder.module}/${folder.id}`,
        label: folder.label,
        description: `${folder.path} · module ${owner} · accordé${folder.grantedBy === "agent" ? " par l’agent" : ""} le ${formatDate(folder.grantedAt)}`,
        actions: [
          {
            id: "revoke",
            label: `Retirer l’accès à ${folder.label}`,
            icon: icon(FolderX),
            danger: true,
            confirm: {
              title: `Retirer l’accès à « ${folder.label} » ?`,
              message: `${owner} ne pourra plus lire ni modifier ${folder.path}. Les fichiers restent sur votre ordinateur.`,
              confirmLabel: "Retirer l’accès",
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
  const sections = [useGrantsSection(snapshot ?? null), useFoldersSection(snapshot ?? null)];
  if (snapshot === null)
    return [
      {
        id: "none",
        content: (
          <EmptyState
            title="Aucun espace de travail ouvert"
            description="Les accès appartiennent à un espace de travail : ouvrez-en un depuis l’accueil d’Alfred."
          />
        ),
      },
    ];
  return sections;
}

/**
 * Historique d’une page : les commits de l’utilisateur qui ont touché son fichier, du plus récent au plus ancien, lus
 * dans son dépôt git sans rien y écrire. « Revenir à la version d’avant » remet dans le fichier le contenu qu’il avait
 * avant un commit, sans commit. Ouvert depuis le menu d’un onglet et depuis l’écran Navigation des Réglages.
 */

import { Undo2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Alert, EmptyState, Modal, Table, type TableColumn, useConfirm } from "socle-ui";
import { intlLocale } from "../../i18n/format";
import { invoke } from "../../lib/native";
import type { Commit, ResolvedPage } from "../../lib/types";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";

/** Fichier de la page dans l’espace, tel que git le connaît. */
export function pageFile(page: Pick<ResolvedPage, "module" | "id">): string {
  return `modules/${page.module}/pages/${page.id}.tsx`;
}

function when(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime())
    ? iso
    : date.toLocaleString(intlLocale(), { dateStyle: "medium", timeStyle: "short" });
}

const COLUMNS: TableColumn[] = [
  { id: "message", label: "Modification" },
  { id: "when", label: "Date", width: 190 },
];

export function PageHistoryDialog({ page, onClose }: { page: ResolvedPage; onClose: () => void }) {
  const [commits, setCommits] = useState<Commit[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [undoing, setUndoing] = useState(false);
  const confirm = useConfirm();

  const load = useCallback(async () => {
    try {
      setCommits(await invoke<Commit[]>("space.history", { path: pageFile(page), limit: 100 }));
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, [page]);

  useEffect(() => {
    void load();
  }, [load]);

  const undo = async (commit: Commit) => {
    const accepted = await confirm({
      title: "Revenir à la version d’avant ce commit ?",
      message: `La page reprend le contenu qu’elle avait avant « ${commit.message} ». Ce que son fichier a reçu depuis est remplacé. Les autres fichiers ne changent pas, et rien n’est commité.`,
      confirmLabel: "Revenir à cette version",
      cancelLabel: "Garder",
      tone: "default",
    });
    if (!accepted) return;
    setUndoing(true);
    try {
      await invoke("space.restoreFile", { commit: commit.id, path: pageFile(page) });
      await useShell.getState().refresh();
      notify({ title: "Version d’avant remise", description: commit.message, tone: "success" });
      await load();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setUndoing(false);
    }
  };

  const rows = (commits ?? []).map((commit, index) => ({
    ...commit,
    when: `${when(commit.date)}${index === 0 ? " · dernière" : ""}`,
  }));

  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      size="lg"
      isBusy={undoing}
      title={`Historique de « ${page.title} »`}
      description={`${pageFile(page)} · commits de votre dépôt git ; Alfred n’en crée pas`}
    >
      {error ? (
        <Alert announce tone="danger" title="L’historique n’a pas pu être lu">
          {error}
        </Alert>
      ) : null}
      {commits?.length === 0 ? (
        <EmptyState
          size="compact"
          title="Aucun commit pour cette page"
          description="Ses modifications apparaissent ici une fois commitées dans le dépôt git de l’espace."
        />
      ) : error && commits === null ? null : (
        <Table
          label={`Modifications de ${page.title}`}
          columns={COLUMNS}
          rows={rows}
          density="compact"
          isLoading={commits === null}
          rowActions={(commit) => [
            {
              icon: <Undo2 size={16} aria-hidden="true" />,
              label: "Revenir à la version d’avant",
              onPress: () => void undo(commit),
            },
          ]}
        />
      )}
    </Modal>
  );
}

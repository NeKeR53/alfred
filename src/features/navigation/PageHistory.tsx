/**
 * Historique d’une page : les commits de l’utilisateur qui ont touché son fichier, du plus récent au plus ancien, lus
 * dans son dépôt git sans rien y écrire. « Revenir à la version d’avant » remet dans le fichier le contenu qu’il avait
 * avant un commit, sans commit. Ouvert depuis le menu d’un onglet et depuis l’écran Navigation des Réglages.
 */

import { Undo2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Alert, EmptyState, Modal, Table, type TableColumn, useConfirm } from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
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

function columns(t: AlfredMessages): TableColumn[] {
  return [
    // Toutes les colonnes se règlent, la première comprise : la dernière prend la place restante (Table, D-530).
    { id: "message", label: t.navigationSettings.pageHistory.change, width: 520 },
    { id: "when", label: t.navigationSettings.pageHistory.date, width: 190, grow: true },
  ];
}

export function PageHistoryDialog({ page, onClose }: { page: ResolvedPage; onClose: () => void }) {
  const [commits, setCommits] = useState<Commit[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [undoing, setUndoing] = useState(false);
  const confirm = useConfirm();
  const t = useT();
  const h = t.navigationSettings.pageHistory;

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
      title: h.undoTitle,
      message: h.undoMessage(commit.message),
      confirmLabel: h.undoConfirm,
      cancelLabel: h.undoCancel,
      tone: "default",
    });
    if (!accepted) return;
    setUndoing(true);
    try {
      await invoke("space.restoreFile", { commit: commit.id, path: pageFile(page) });
      await useShell.getState().refresh();
      notify({ title: h.undone, description: commit.message, tone: "success" });
      await load();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setUndoing(false);
    }
  };

  const rows = (commits ?? []).map((commit, index) => ({
    ...commit,
    when: `${when(commit.date)}${index === 0 ? h.latest : ""}`,
  }));

  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      size="lg"
      // Le tableau touche les bords de la modale (D-638) ; une erreur garde la marge de son encart.
      bodyPadding={error ? "standard" : "none"}
      isBusy={undoing}
      title={h.title(page.title)}
      description={h.description(pageFile(page))}
    >
      {error ? (
        <Alert announce tone="danger" title={h.readFailed}>
          {error}
        </Alert>
      ) : null}
      {commits?.length === 0 ? (
        <EmptyState size="compact" title={h.emptyTitle} description={h.emptyDescription} />
      ) : error && commits === null ? null : (
        <Table
          label={h.tableLabel(page.title)}
          columns={columns(t)}
          rows={rows}
          density="compact"
          isLoading={commits === null}
          rowActions={(commit) => [
            {
              icon: <Undo2 size={16} aria-hidden="true" />,
              label: h.undo,
              onPress: () => void undo(commit),
            },
          ]}
        />
      )}
    </Modal>
  );
}

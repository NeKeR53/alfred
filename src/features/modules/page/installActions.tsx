/**
 * Boutons d’un module dans Réglages → Extensions → Modules et dans la fenêtre d’un marketplace : de petits boutons
 * icônes, sans texte (nom accessible et info-bulle), toujours visibles (D-667). Non installé : « Installer » ; un clic
 * installe sans détail (`installModule`), puis l’onboarding s’ouvre. Installé : « Lancer la configuration », qui
 * reprend le parcours à la première étape incomplète, et « Désinstaller », avec confirmation.
 */
import { Download, ListChecks, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";
import type { ListItemAction, TableCellIconAction } from "socle-ui";
import { useT } from "../../../i18n";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { installModule } from "../../setup/install";
import { openOnboarding } from "../../setup/Onboarding";
import { UninstallDialog } from "../dialogs";
import { type CatalogEntry, moduleActions } from "../store";

const icon = { size: 16, "aria-hidden": true } as const;

/** Une raison de ne pas pouvoir installer ce module, ou rien. */
export function cannotInstall(entry: CatalogEntry, reason: string): string | undefined {
  return entry.module.blocked ?? (entry.module.conflict || entry.module.error ? reason : undefined);
}

/** Ce qu’une ligne dit d’un module, pour choisir ses boutons. */
export interface ModuleRowState {
  module: string;
  name: string;
  installed: boolean;
  /** Entrée du catalogue, pour l’installer. */
  entry?: CatalogEntry;
}

export function useInstallActions(): {
  /** Boutons d’une case de tableau : un ou deux, selon que le module est installé. */
  cell: (row: ModuleRowState) => TableCellIconAction[];
  /** Les mêmes, au bout d’un élément de liste. */
  item: (row: ModuleRowState) => ListItemAction[];
  dialogs: ReactNode;
} {
  const t = useT();
  const l = t.modules.creator.list;
  const summaries = useShell((state) => state.snapshot?.modules);
  const [removing, setRemoving] = useState<string | null>(null);
  const removed = removing ? summaries?.find((summary) => summary.id === removing) : undefined;
  const blockedReason = (row: ModuleRowState) =>
    !row.installed && row.entry ? cannotInstall(row.entry, t.modules.installed.cannotInstall) : undefined;
  const cell = (row: ModuleRowState): TableCellIconAction[] => {
    if (!row.installed) {
      const entry = row.entry;
      if (!entry) return [];
      const blocked = blockedReason(row);
      return [
        {
          icon: <Download {...icon} />,
          label: l.install(row.name),
          onPress: () => installModule(entry),
          ...(blocked ? { disabledReason: blocked } : {}),
        },
      ];
    }
    return [
      {
        icon: <ListChecks {...icon} />,
        label: l.onboarding(row.name),
        onPress: () => openOnboarding(row.module, "resume"),
      },
      {
        icon: <Trash2 {...icon} />,
        label: l.uninstall(row.name),
        onPress: () => setRemoving(row.module),
      },
    ];
  };
  const item = (row: ModuleRowState): ListItemAction[] =>
    cell(row).map(({ icon: visual, label, onPress, disabledReason }) => ({
      icon: visual,
      label,
      onPress: () => void onPress(),
      ...(disabledReason ? { isDisabled: true } : {}),
    }));
  return {
    cell,
    item,
    dialogs: removed ? (
      <UninstallDialog
        module={removed}
        onClose={() => setRemoving(null)}
        onConfirm={async (deleteData) => {
          await moduleActions.uninstall(removed.id, deleteData);
          setRemoving(null);
          notify({
            title: t.modules.installed.removed(removed.name),
            description: deleteData ? t.modules.installed.dataDeleted : t.modules.installed.dataKept,
            tone: "success",
          });
        }}
      />
    ) : null,
  };
}

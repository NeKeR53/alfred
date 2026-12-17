/**
 * La case « Installé » d’un module, dans Modules et dans la fenêtre d’un marketplace : cocher lance l’installation
 * (`InstallFlow`, qui montre ce que le module apporte), décocher demande la confirmation de la désinstallation. La case
 * suit l’espace : elle ne change qu’une fois le module installé ou retiré.
 */
import { type ReactNode, useState } from "react";
import { useT } from "../../../i18n";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { UninstallDialog } from "../dialogs";
import { type CatalogEntry, moduleActions } from "../store";
import { InstallFlow } from "./available";

export interface InstallToggle {
  install: (entry: CatalogEntry) => void;
  uninstall: (module: string) => void;
  dialogs: ReactNode;
}

/** Une raison de ne pas pouvoir installer ce module, ou rien. */
export function cannotInstall(entry: CatalogEntry, reason: string): string | undefined {
  return entry.module.blocked ?? (entry.module.conflict || entry.module.error ? reason : undefined);
}

export function useInstallToggle(): InstallToggle {
  const t = useT();
  const summaries = useShell((state) => state.snapshot?.modules);
  const [installing, setInstalling] = useState<CatalogEntry | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const removed = removing ? summaries?.find((summary) => summary.id === removing) : undefined;
  return {
    install: setInstalling,
    uninstall: setRemoving,
    dialogs: (
      <>
        {installing ? <InstallFlow entry={installing} onClose={() => setInstalling(null)} /> : null}
        {removed ? (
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
        ) : null}
      </>
    ),
  };
}

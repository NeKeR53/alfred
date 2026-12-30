/**
 * Les données d’un module (ses tables et ses fichiers) dans un fichier .json, et leur reprise. Le sélecteur du système
 * dit où ; Alfred sauvegarde l’état actuel avant de le remplacer.
 */

import { useConfirm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { pickFile, pickSaveFile } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { core } from "./core";

const failed = (title: string) => (failure: unknown) =>
  notify({ title, description: errorMessage(failure), tone: "error" });

export async function exportModuleData(module: string, name: string): Promise<void> {
  const t = messages().backups;
  const day = new Date().toISOString().slice(0, 10);
  const path = await pickSaveFile(t.exportPick(name), `${module}-${day}.json`);
  if (!path) return;
  await core.backupsExportModule({ module, path }).then(
    () =>
      notify({
        title: t.exported(name),
        description: path,
        tone: "success",
        action: { label: t.showFile, run: () => void core.filesReveal({ path }).catch(failed(t.notShown)) },
      }),
    failed(t.exportFailed),
  );
}

/** Remplace les données d’un module par celles d’un fichier, après accord. */
export function useImportModuleData(): (module: string, name: string) => Promise<void> {
  const confirm = useConfirm();
  const t = useT().backups;
  return async (module, name) => {
    const path = await pickFile(t.importPick);
    if (!path) return;
    const accepted = await confirm({
      title: t.importTitle(name),
      message: t.importMessage,
      confirmLabel: t.import,
      tone: "danger",
    });
    if (!accepted) return;
    await core.backupsImportModule({ module, path }).then(async () => {
      notify({ title: t.imported, description: name, tone: "success" });
      await useShell.getState().refresh();
    }, failed(t.importFailed));
  };
}

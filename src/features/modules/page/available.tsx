/**
 * Modules disponibles dans les marketplaces de modules : leur fiche (en lecture seule) et leur installation, par le
 * parcours d’import existant. Plugins → Modules les liste à côté des modules installés.
 */
import { useT } from "../../../i18n";
import { notify } from "../../../shell/notifications";
import { InstallDialog } from "../dialogs";
import { type CatalogEntry, moduleActions } from "../store";
import { openModules } from "./open";

/** Fenêtre « Importer » d’un module disponible ; à la fin, la fiche suit le module installé. */
export function InstallFlow({ entry, onClose }: { entry: CatalogEntry; onClose: () => void }) {
  const t = useT();
  return (
    <InstallDialog
      module={entry.module}
      marketplace={entry.marketplace}
      onClose={onClose}
      onConfirm={async () => {
        await moduleActions.install(entry.marketplace.id, entry.module.id, entry.module.version);
        onClose();
        notify({
          title: t.modules.catalog.installed(entry.module.name),
          description: t.modules.catalog.installedHint,
          tone: "success",
          action: { label: t.modules.store.openCard, run: () => openModules({ module: entry.module.id }) },
        });
      }}
    />
  );
}

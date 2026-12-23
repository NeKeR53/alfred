import { useState } from "react";
import type { SettingsSection } from "socle-ui";
import type { ModuleSummary } from "../../../lib/types";
import { isModuleHidden } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";
import { accountEditorHeading } from "../../clients/AccountEditor";
import { accountPagesSection } from "../../clients/AccountPages";
import { type ServiceEditing, ServiceEditor } from "../../clients/ServiceEditor";
import { useClients } from "../../clients/useClients";
import { useModuleContentSections } from "../ModuleContents";

const NO_MODULES: ModuleSummary[] = [];

/**
 * Contenu d’un module, partagé entre l’usage (les comptes de ses services) et la création (pages, exemple,
 * fonctions) ; l’édition d’un compte remplace la liste tant qu’elle dure (`editing`).
 */
export function useModuleContent(moduleId: string): {
  usage: SettingsSection[];
  creation: SettingsSection[];
  editing: SettingsSection[] | null;
} {
  const snapshot = useShell((state) => state.snapshot);
  const modules = snapshot?.modules ?? NO_MODULES;
  const module = modules.find((candidate) => candidate.id === moduleId);
  const services = useClients();
  const [editing, setEditing] = useState<ServiceEditing>();
  const nameOf = (id: string) => modules.find((candidate) => candidate.id === id)?.name || id;
  const { usage, creation } = useModuleContentSections({
    module: editing ? undefined : module,
    modules,
    snapshot: snapshot ?? null,
    services,
    onEditService: setEditing,
    hidden: module ? (snapshot ? isModuleHidden(snapshot, module.id) : module.hidden) : false,
    nameOf,
  });
  if (editing) {
    const { client, instance } = editing;
    const pages = instance ? accountPagesSection(snapshot, client, instance) : null;
    const sections: SettingsSection[] = [
      {
        id: "account",
        ...accountEditorHeading(client, client.simple ? client.instances[0] : instance),
        content: (
          <ServiceEditor
            editing={editing}
            redirectUri={services.overview?.redirectUri ?? null}
            onDone={() => {
              setEditing(undefined);
              void services.load();
            }}
          />
        ),
      },
      ...(pages ? [pages] : []),
    ];
    return { usage, creation, editing: sections };
  }
  return { usage, creation, editing: null };
}

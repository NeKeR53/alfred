/**
 * Réglages d’un module, ouverts depuis sa fiche (« Comptes et pages… ») : ses pages et leurs onglets, les comptes de
 * ses services (ajout, connexion OAuth, approbation, plusieurs comptes), ses fonctions et leurs tests, ses données
 * d’exemple. C’est l’éditeur de l’ancienne rubrique Modules, dans `SettingsPage` (modale `xl`) : la fiche du panneau
 * de détail montre l’état, ces réglages se modifient ici.
 */
import { Boxes, Cpu } from "lucide-react";
import { useState } from "react";
import { Modal, SettingsPage, type SettingsSection } from "socle-ui";
import { useT } from "../../../i18n";
import type { ModuleSummary } from "../../../lib/types";
import { isModuleHidden } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";
import { useAgentChoiceRow } from "../../agentSettings/AgentSettings";
import { useModuleAiSection } from "../../aiModels/secretSettings";
import { accountEditorHeading } from "../../clients/AccountEditor";
import { accountPagesSection } from "../../clients/AccountPages";
import { type ServiceEditing, ServiceEditor } from "../../clients/ServiceEditor";
import { useClients } from "../../clients/useClients";
import { useModuleContentSections } from "../ModuleContents";

const NO_MODULES: ModuleSummary[] = [];

/** Sections des réglages d’un module ; l’édition d’un compte remplace la liste tant qu’elle dure. */
export function useModuleSettingsSections(moduleId: string): SettingsSection[] {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const modules = snapshot?.modules ?? NO_MODULES;
  const module = modules.find((candidate) => candidate.id === moduleId);
  const services = useClients();
  const [editing, setEditing] = useState<ServiceEditing>();
  const nameOf = (id: string) => modules.find((candidate) => candidate.id === id)?.name || id;
  const sections = useModuleContentSections({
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
    return [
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
  }
  if (sections.length > 0) return sections;
  return [{ id: "empty", title: t.modules.settings.accountsAndPages, emptyMessage: t.modules.settings.empty }];
}

function Content({ module }: { module: string }) {
  const t = useT();
  const sections = useModuleSettingsSections(module);
  // Modèles d’IA du module : ses données secrètes ou non, et le modèle de ses agents (mêmes menus que Réglages → Agent).
  const ai = useModuleAiSection(module, useAgentChoiceRow());
  const [selected, setSelected] = useState("module");
  return (
    <SettingsPage
      groups={[
        {
          id: "module",
          categories: [
            {
              id: "module",
              label: t.modules.settings.accountsAndPages,
              icon: <Boxes size={16} aria-hidden="true" />,
              sections,
            },
            {
              id: "ai",
              label: t.modules.settings.aiModels,
              icon: <Cpu size={16} aria-hidden="true" />,
              keywords: t.modules.settings.aiKeywords,
              sections: [ai],
            },
          ],
        },
      ]}
      selectedId={selected}
      onSelectionChange={setSelected}
    />
  );
}

/** Modale `xl` des réglages d’un module. */
export function ModuleSettingsDialog({ module, onClose }: { module: ModuleSummary; onClose: () => void }) {
  const t = useT();
  return (
    <Modal
      isOpen
      size="xl"
      title={t.modules.settings.title(module.name)}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Content module={module.id} />
    </Modal>
  );
}

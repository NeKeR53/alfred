/**
 * Page d’un module dans Réglages (groupe « Modules », une entrée par module) : tous ses réglages au même endroit.
 * D’abord son modèle d’IA (harnais, modèle et effort de ses agents, données secrètes), puis les modèles de ses
 * fonctionnalités d’IA, ses pages, les comptes de ses services, ses données d’exemple, ses fonctions avec leur
 * provenance (module, skill, agent), et enfin son skill et sa mise en route. Le menu « … » d’une section du menu, la
 * fiche du module dans Plugins et la vue d’ensemble des modèles d’IA ouvrent cette page (`openModuleSettings`).
 */
import { useEffect, useState } from "react";
import type { Setting, SettingsSection } from "socle-ui";
import { useT } from "../../../i18n";
import { pickFolder } from "../../../lib/native";
import type { ModuleSummary } from "../../../lib/types";
import { isModuleHidden } from "../../../shell/navigationLayout";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { useAgentChoiceRow } from "../../agentSettings/AgentSettings";
import { useModuleFeaturesSection } from "../../aiModels/AiModelsSettings";
import { useModuleAiSection } from "../../aiModels/secretSettings";
import { accountEditorHeading } from "../../clients/AccountEditor";
import { accountPagesSection } from "../../clients/AccountPages";
import { type ServiceEditing, ServiceEditor } from "../../clients/ServiceEditor";
import { useClients } from "../../clients/useClients";
import { openOnboarding } from "../../setup/Onboarding";
import { useSkills } from "../../skills/store";
import { errorMessage } from "../api";
import { useModuleContentSections } from "../ModuleContents";
import { moduleActions, useModules } from "../store";
import { openModules } from "./open";

const NO_MODULES: ModuleSummary[] = [];

/** Préfixe des entrées de module dans les Réglages : `module:<id>`. */
export const MODULE_SETTINGS_PREFIX = "module:";

/**
 * Pages, comptes, données d’exemple et fonctions d’un module ; l’édition d’un compte remplace la liste tant qu’elle
 * dure (`editing`).
 */
function useModuleContent(moduleId: string): { sections: SettingsSection[]; editing: boolean } {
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
    return { sections, editing: true };
  }
  if (sections.length > 0) return { sections, editing: false };
  return {
    sections: [{ id: "empty", title: t.modules.settings.contents, emptyMessage: t.modules.settings.empty }],
    editing: false,
  };
}

/** Pages, comptes, données d’exemple et fonctions d’un module (sans ses modèles d’IA ni sa mise en route). */
export function useModuleSettingsSections(moduleId: string): SettingsSection[] {
  return useModuleContent(moduleId).sections;
}

/**
 * Dossiers de l’ordinateur accordés au module (`folders.rs`, gardés dans la base d’Alfred, hors de l’espace) : l’agent
 * de ses pages y lit et y écrit sans demande, et nulle part ailleurs. L’utilisateur les choisit dans le sélecteur du
 * système ; un dossier retiré vaut dès la conversation suivante.
 */
function useModuleFoldersSection(moduleId: string): SettingsSection {
  const t = useT();
  const m = t.modules.settings;
  const folders = useModules((state) => state.folders[moduleId]);
  const failure = useModules((state) => state.failures.folders);
  useEffect(() => {
    void useModules.getState().loadFolders(moduleId);
  }, [moduleId]);
  const failed = (title: string) => (error: unknown) =>
    notify({ title, description: errorMessage(error), tone: "error" });
  const add = async () => {
    const path = await pickFolder(m.foldersPick);
    if (!path) return;
    await moduleActions
      .grantFolder(moduleId, path)
      .then(() => useModules.getState().loadFolders(moduleId))
      .catch(failed(m.folderNotAdded));
  };
  return {
    id: "folders",
    title: m.foldersTitle,
    description: failure && !folders ? failure : m.foldersHint,
    actions: [{ id: "add", label: m.addFolder, onPress: () => void add() }],
    isLoading: folders === undefined && !failure,
    emptyMessage: m.noFolder,
    settings: (folders ?? []).map((folder) => ({
      id: `folder:${folder.id}`,
      type: "item" as const,
      label: folder.label,
      code: folder.path,
      actions: [
        {
          id: "remove",
          label: m.removeFolder,
          onPress: () => void moduleActions.revokeFolder(moduleId, folder.id).catch(failed(m.folderNotRemoved)),
        },
      ],
    })),
  };
}

/** Son skill (et d’où il vient), puis sa mise en route et sa fiche dans Plugins. */
function useModuleSetupSection(moduleId: string): SettingsSection {
  const t = useT();
  const m = t.modules.settings;
  const overview = useModules((state) => state.overview);
  const entry = overview?.find((candidate) => candidate.module === moduleId);
  // La fiche des modules se lit en fond si la page Plugins ne l’a pas encore lue.
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
  }, []);
  const skill = entry?.skill;
  // Le skill livré par le module : donné à l’agent (actif) ou non, réglable ici.
  const skills = useSkills((state) => state.list);
  useEffect(() => {
    if (skill && !useSkills.getState().list) void useSkills.getState().load();
  }, [skill]);
  const delivered = skill ? skills?.space.find((candidate) => candidate.name === skill.name) : undefined;
  const toggleSkill = (name: string, active: boolean) =>
    void useSkills
      .getState()
      .setActive(name, active)
      .catch((failure: unknown) =>
        notify({ title: m.skillNotChanged, description: errorMessage(failure), tone: "error" }),
      );
  const rows: Setting[] = [
    ...(skill
      ? [
          {
            id: "skill",
            type: "item" as const,
            label: m.skill(skill.name),
            description: [m.skillHint, skill.source ? m.skillSource(skill.source) : null, ...skill.problems]
              .filter(Boolean)
              .join(" "),
            tags: skill.problems.length
              ? [{ label: m.skillToCheck, tone: "warning" as const }]
              : delivered
                ? [
                    delivered.active
                      ? { label: m.skillActive, tone: "success" as const }
                      : { label: m.skillInactive, tone: "neutral" as const },
                  ]
                : [],
            actions: [
              ...(delivered
                ? [
                    {
                      id: "active",
                      label: delivered.active ? m.takeSkill : m.giveSkill,
                      onPress: () => toggleSkill(delivered.name, !delivered.active),
                    },
                  ]
                : []),
              {
                id: "open",
                label: m.openSkill,
                onPress: () => openModules({ tab: "skills", entry: `space:${skill.name}` }),
              },
            ],
          },
        ]
      : []),
    {
      id: "onboarding",
      type: "item",
      label: m.onboarding,
      description: m.onboardingHint,
      actions: [{ id: "configure", label: m.configure, onPress: () => openOnboarding(moduleId, "intro") }],
    },
    {
      id: "plugins",
      type: "item",
      label: m.card,
      description: m.cardHint,
      actions: [{ id: "open", label: m.openCard, onPress: () => openModules({ module: moduleId }) }],
    },
  ];
  return { id: "setup", title: m.setupTitle, settings: rows };
}

/**
 * Toutes les sections de la page d’un module dans Réglages. Pendant l’édition d’un compte, l’éditeur prend toute la
 * page, comme avant.
 */
export function useModulePageSections(moduleId: string): SettingsSection[] {
  // Modèles d’IA du module : ses données secrètes ou non, et le modèle de ses agents (mêmes menus que Réglages → Agent).
  const ai = useModuleAiSection(moduleId, useAgentChoiceRow());
  const features = useModuleFeaturesSection(moduleId);
  const setup = useModuleSetupSection(moduleId);
  const folders = useModuleFoldersSection(moduleId);
  const content = useModuleContent(moduleId);
  if (content.editing) return content.sections;
  // Les fonctionnalités d’IA ne s’affichent que si le module en a, ou si leur lecture a échoué.
  const hasFeatures = (features.settings?.length ?? 0) > 0 || Boolean(features.content) || features.isLoading;
  return [ai, ...(hasFeatures ? [features] : []), ...content.sections, folders, setup];
}

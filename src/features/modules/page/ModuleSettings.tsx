/**
 * Page d’un module dans Réglages (groupe « Modules », une entrée par module) : comment l’utilisateur s’en sert, lui.
 * Son modèle d’IA (assistant, modèle, données secrètes), les modèles de ses fonctionnalités d’IA, les comptes de ses
 * services, les dossiers de l’ordinateur qu’il lui donne, et la mise en route. Ce qui sert à fabriquer le module
 * (pages, fonctions et leur vérification, automatisations, skills, données d’exemple) est dans la vue « Création » de
 * sa fiche (`ModuleCreation`). Le menu « … » d’une section du menu, la fiche du module et la vue d’ensemble des
 * modèles d’IA ouvrent cette page (`openModuleSettings`).
 */
import { FileSearch, FolderPlus, Play, RotateCcw, Trash2, Undo2 } from "lucide-react";
import { useEffect, useState } from "react";
import type { SettingsSection, StatusTone } from "socle-ui";
import { useT } from "../../../i18n";
import { pickFile, pickFolder } from "../../../lib/native";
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
import { useModuleSetup } from "../../setup/useModuleSetup";
import { errorMessage } from "../api";
import { useModuleContentSections } from "../ModuleContents";
import { type ModuleCli, moduleActions, useModules } from "../store";

const NO_MODULES: ModuleSummary[] = [];

/** Préfixe des entrées de module dans les Réglages : `module:<id>`. */
export const MODULE_SETTINGS_PREFIX = "module:";

const icon = { size: 16, "aria-hidden": true } as const;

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

/** Comptes des services d’un module (sans ses modèles d’IA, ses dossiers ni sa mise en route). */
export function useModuleSettingsSections(moduleId: string): SettingsSection[] {
  const { usage, editing } = useModuleContent(moduleId);
  return editing ?? usage;
}

/**
 * Dossiers de l’ordinateur accordés au module (`folders.rs`, gardés dans la base d’Alfred, hors de l’espace) : l’agent
 * de ses pages y lit et y écrit sans demande, et nulle part ailleurs. L’utilisateur les choisit dans le sélecteur du
 * système ; un dossier retiré vaut dès la conversation suivante. Le bouton d’ajout est l’action de la section, à côté
 * de son titre ; une liste vide tient en un mot.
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
    description: failure && !folders ? failure : undefined,
    // La seule action de la section : un bouton direct, pas un menu « … ».
    actions: [
      { id: "add", label: m.addFolder, icon: <FolderPlus {...icon} />, primary: true, onPress: () => void add() },
    ],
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
          icon: <Trash2 {...icon} />,
          onPress: () => void moduleActions.revokeFolder(moduleId, folder.id).catch(failed(m.folderNotRemoved)),
        },
      ],
    })),
  };
}

const CLI_TONE: Record<ModuleCli["state"], StatusTone> = {
  ok: "success",
  missing: "danger",
  outdated: "warning",
  unknownVersion: "neutral",
};

/**
 * Outils en ligne de commande du module (`"cli"` de `module.json` ou de son skill) : trouvés ou non sur ce poste,
 * leur version et celle attendue. La commande d’installation se copie, Alfred ne la lance jamais. Un outil
 * introuvable se choisit dans le sélecteur du système ; ce choix est gardé dans la base d’Alfred. La lecture lance
 * `--version` de chaque outil : elle se fait à l’ouverture, hors du fil principal. Sans outil, la section n’existe pas.
 */
function useModuleCliSection(moduleId: string): SettingsSection | null {
  const m = useT().modules.settings;
  const tools = useModules((state) => state.cli[moduleId]);
  const failure = useModules((state) => state.failures.cli);
  useEffect(() => {
    void useModules.getState().loadCli(moduleId);
  }, [moduleId]);
  if (tools && tools.length === 0) return null;
  const reload = () => useModules.getState().loadCli(moduleId);
  const failed = (error: unknown) => notify({ title: m.cliNotChosen, description: errorMessage(error), tone: "error" });
  const choose = async (tool: ModuleCli) => {
    const path = await pickFile(m.cliPick(tool.command));
    if (!path) return;
    await moduleActions.chooseCli(moduleId, tool.name, path).then(reload).catch(failed);
  };
  return {
    id: "cli",
    title: m.cliTitle,
    description: failure && !tools ? failure : m.cliHint,
    isLoading: tools === undefined && !failure,
    statusColumn: true,
    settings: (tools ?? []).map((tool) => ({
      id: `cli:${tool.name}`,
      type: "item" as const,
      label: tool.command,
      description: tool.path ?? (tool.install ? m.cliInstallWith(tool.install) : m.cliNotFound),
      code: tool.version ? (tool.expected ? m.cliVersions(tool.version, tool.expected) : tool.version) : undefined,
      tags: [{ label: m.cliState[tool.state], tone: CLI_TONE[tool.state] }],
      actions: [
        ...(tool.install && tool.state !== "ok"
          ? [{ id: "install", kind: "copy" as const, label: m.cliCopyInstall, copyValue: tool.install }]
          : []),
        ...(tool.state === "missing" || tool.chosen
          ? [
              {
                id: "choose",
                label: m.cliChoose,
                icon: <FileSearch {...icon} />,
                onPress: () => choose(tool),
              },
            ]
          : []),
        ...(tool.chosen
          ? [
              {
                id: "forget",
                label: m.cliForget,
                icon: <Undo2 {...icon} />,
                onPress: () => moduleActions.chooseCli(moduleId, tool.name, null).then(reload).catch(failed),
              },
            ]
          : []),
      ],
    })),
  };
}

/**
 * Mise en route, en tête de page : un seul bouton, nommé d’après ce qui reste à faire (« Configurer Clever Cloud ») ;
 * il ouvre le parcours sur cette étape. Tout est prêt : « Reconfigurer », depuis le début. L’état vient de la lecture
 * partagée de la configuration (`useModuleSetup`) : tant qu’elle n’a pas répondu, « Configurer ».
 */
function useModuleSetupSection(moduleId: string): SettingsSection {
  const m = useT().modules.settings;
  const setup = useModuleSetup().of(moduleId);
  const step = setup?.steps.find((candidate) => !candidate.optional && candidate.state !== "ready");
  const model = setup?.aiSteps?.find((candidate) => !candidate.optional && candidate.state !== "ready");
  const next = step?.label ?? model?.label;
  const ready = setup?.ready === true && !next;
  return {
    id: "setup",
    actions: [
      {
        id: "configure",
        label: ready ? m.reconfigure : next ? m.configureNext(next) : m.configureModule,
        icon: ready ? <RotateCcw {...icon} /> : <Play {...icon} />,
        primary: !ready,
        onPress: () => (ready ? openOnboarding(moduleId, "intro") : openOnboarding(moduleId, "resume", step?.key)),
      },
    ],
  };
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
  const cli = useModuleCliSection(moduleId);
  const content = useModuleContent(moduleId);
  if (content.editing) return content.editing;
  // Les fonctionnalités d’IA ne s’affichent que si le module en a, ou si leur lecture a échoué.
  const hasFeatures = (features.settings?.length ?? 0) > 0 || Boolean(features.content) || features.isLoading;
  return [setup, ai, ...(hasFeatures ? [features] : []), ...content.usage, folders, ...(cli ? [cli] : [])];
}

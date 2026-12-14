/**
 * Section « Outils en ligne de commande » d’un module, partagée par sa page des Réglages et son panneau de détail
 * sur la page Création. `null` tant que le module ne déclare aucun outil.
 */
import { FileSearch, Undo2 } from "lucide-react";
import { useEffect } from "react";
import type { SettingsSection, StatusTone } from "socle-ui";
import { useT } from "../../../i18n";
import { pickFile } from "../../../lib/native";
import { notify } from "../../../shell/notifications";
import { errorMessage } from "../api";
import { type ModuleCli, moduleActions, useModules } from "../store";

const icon = { size: 16, "aria-hidden": true } as const;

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
export function useModuleCliSection(moduleId: string): SettingsSection | null {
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

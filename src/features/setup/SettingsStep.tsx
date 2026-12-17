/**
 * Étape « Réglages » de l’onboarding : ce que le module demande encore, hors skills et comptes. Le modèle d’IA d’une
 * fonctionnalité quand il y a un choix à faire (`AiNeedStep`), et les outils en ligne de commande du poste (`cli` de
 * `module.json`) : trouvés dans la bonne version, ou à installer, ou à désigner dans le sélecteur du système. Sous
 * Windows, un outil manquant s’installe d’un clic par Scoop (`cli.installScoop`), supposé configuré sur le poste.
 *
 * Chemin de chargement : les modèles viennent de `modules.setup`, déjà lu ; les outils de `cli.list`, lu une fois à
 * l’ouverture du parcours (il lance `--version` de chaque outil, hors du fil principal du cœur) et suivi par le store
 * des modules. Un outil pas encore lu ne retient pas l’affichage ; une lecture en échec le dit dans un encart.
 * L’installation par Scoop tourne hors du fil principal du cœur : la ligne dit « Installation… » tout de suite, les
 * autres lignes restent utilisables ; à la fin, l’état se relit ; un échec se dit par une notification.
 */
import { Download, FileSearch, LoaderCircle, RefreshCw, Terminal } from "lucide-react";
import { useState } from "react";
import { Alert, List, PageSection } from "socle-ui";
import { useT } from "../../i18n";
import { Stack } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { pickFile } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { stateText } from "../modules/page/ModuleCliSection";
import { type ModuleCli, moduleActions, useModules } from "../modules/store";
import { AiNeedStep } from "./AiNeedStep";
import type { AiSetupStep } from "./api";

const icon = { size: 16, "aria-hidden": true } as const;

export function SettingsStep({
  module,
  moduleName,
  models,
  tools,
  onSetupChanged,
}: {
  module: string;
  moduleName: string;
  models: AiSetupStep[];
  tools: ModuleCli[];
  onSetupChanged: () => void;
}) {
  const t = useT();
  const m = t.modules.settings;
  const f = t.setup.flow;
  const failure = useModules((state) => state.failures.cli);
  const reload = () => useModules.getState().loadCli(module);
  const [installing, setInstalling] = useState<string[]>([]);
  const install = async (tool: ModuleCli) => {
    setInstalling((names) => [...names, tool.name]);
    try {
      await moduleActions.installCliWithScoop(module, tool.name);
    } catch (error) {
      notify({ title: f.toolNotInstalled(tool.command), description: errorMessage(error), tone: "error" });
    }
    await reload();
    setInstalling((names) => names.filter((name) => name !== tool.name));
  };
  const choose = async (tool: ModuleCli) => {
    const path = await pickFile(m.cliPick(tool.command));
    if (!path) return;
    try {
      await moduleActions.chooseCli(module, tool.name, path);
      await reload();
    } catch (error) {
      notify({ title: m.cliNotChosen, description: errorMessage(error), tone: "error" });
    }
  };
  return (
    <Stack gap="lg">
      {models.map((step) => (
        <AiNeedStep key={step.key} step={step} moduleName={moduleName} onChanged={onSetupChanged} />
      ))}
      {tools.length > 0 ? (
        <PageSection title={m.cliTitle} description={f.toolsHint(moduleName)}>
          <Stack gap="md">
            {failure ? (
              <Alert tone="danger" title={f.toolsUnreadable} action={{ label: f.retry, onPress: () => void reload() }}>
                {failure}
              </Alert>
            ) : null}
            <List
              label={m.cliTitle}
              selectionMode="none"
              leading="icon"
              lines="two"
              items={tools.map((tool) => ({
                id: tool.name,
                title: tool.command,
                subtitle: stateText(m, tool),
                visual: <Terminal {...icon} />,
                status:
                  tool.state === "ok"
                    ? { label: f.toolReady, tone: "success" as const }
                    : installing.includes(tool.name)
                      ? { label: f.toolInstalling, tone: "running" as const }
                      : { label: f.toolMissing, tone: "warning" as const },
              }))}
              itemAction={(item) => {
                const tool = tools.find((candidate) => candidate.name === item.id);
                if (!tool || tool.state === "ok") return undefined;
                if (installing.includes(tool.name))
                  return {
                    icon: <LoaderCircle {...icon} />,
                    label: f.toolInstalling,
                    onPress: () => {},
                    isDisabled: true,
                  };
                return [
                  // Scoop relit l’état lui-même : son bouton prend la place de « Vérifier à nouveau ».
                  tool.scoop
                    ? {
                        icon: <Download {...icon} />,
                        label: f.toolScoop(tool.command),
                        onPress: () => void install(tool),
                      }
                    : {
                        icon: <RefreshCw {...icon} />,
                        label: f.toolRecheck(tool.command),
                        onPress: () => void reload(),
                      },
                  {
                    icon: <FileSearch {...icon} />,
                    label: f.toolChoose(tool.command),
                    onPress: () => void choose(tool),
                  },
                ];
              }}
            />
          </Stack>
        </PageSection>
      ) : null}
    </Stack>
  );
}

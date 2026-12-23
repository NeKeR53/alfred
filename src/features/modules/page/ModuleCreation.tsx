/**
 * Morceaux partagés entre la page de création d’un module et sa page des Réglages : l’agent qu’il impose, la façon dont
 * il se met à jour, le dépôt de son équipe. Rien ici n’écrit dans le dossier d’un skill.
 */
import { RefreshCw } from "lucide-react";
import type { SettingsSection } from "socle-ui";
import { useT } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import type { ModuleSummary } from "../../../lib/types";
import { notify } from "../../../shell/notifications";
import type { Provider } from "../../agent/harness/types";
import { type ImposedAgent, setImposedAgent } from "../../agent/moduleAgent";
import type { ModelChoice } from "../../agent/panel/agentPreferences";
import { useAgentChoiceRow } from "../../agentSettings/modelChoice";
import { type UpdatePolicy, usePolicies } from "../../updates/policy";
import { moduleActions, useModules } from "../store";

const icon = { size: 16, "aria-hidden": true } as const;

/**
 * Rubrique Agent : ce que le créateur impose à l’agent du module, devant le choix de l’utilisateur. Harnais, modèle
 * et effort (mêmes menus que Réglages → Agent), puis l’autorisation ; l’autonomie totale ne s’impose pas.
 */
export function useImposedAgentSection(module: ModuleSummary): SettingsSection {
  const t = useT();
  const a = t.modules.moduleAgent;
  const levels = t.agentSettings.autonomyLevels;
  const choiceRow = useAgentChoiceRow();
  const agent = module.agent ?? {};
  const locked = module.readOnly;
  const save = (next: ImposedAgent) => setImposedAgent(module.id, next);
  const model: ModelChoice | null = agent.provider
    ? {
        provider: agent.provider as Provider,
        ...(agent.model ? { model: agent.model } : {}),
        ...(agent.effort ? { effort: agent.effort } : {}),
      }
    : null;
  const modelRow = choiceRow(
    "impose-model",
    t.aiModels.secret.module.agents,
    locked ? a.readOnly : a.imposeHint,
    model,
    (next) => save({ autonomy: agent.autonomy, provider: next?.provider, model: next?.model, effort: next?.effort }),
    a.free,
  );
  return {
    id: "agent",
    settings: [
      { ...modelRow, isDisabled: locked },
      {
        id: "impose-autonomy",
        type: "select",
        label: a.autonomy,
        description: locked ? a.readOnly : a.imposeHint,
        isDisabled: locked,
        value: agent.autonomy ?? "free",
        options: [
          { id: "free", label: a.free },
          { id: "strict", label: levels.strict.label },
          { id: "workspace", label: a.workspace },
          { id: "ask", label: levels.ask.label },
        ],
        onChange: (id) =>
          save({ ...agent, autonomy: id === "free" ? undefined : (id as NonNullable<ImposedAgent["autonomy"]>) }),
      },
    ],
  };
}

/**
 * Change la politique d’un module : effet immédiat dans la liste des mises à jour. Si le cœur refuse, la valeur d’avant
 * revient ici, et `usePolicies` le dit : rien à ajouter chez l’appelant.
 */
export async function setModulePolicy(module: string, next: UpdatePolicy | null) {
  const patch = (own: UpdatePolicy | null | undefined) =>
    useModules.setState((state) => ({
      updates: state.updates.map((update) =>
        update.module === module
          ? { ...update, ownPolicy: own, policy: own ?? update.inheritedPolicy, pinned: own === "blocked" }
          : update,
      ),
    }));
  const before = useModules.getState().updates.find((update) => update.module === module)?.ownPolicy;
  patch(next);
  if (!(await usePolicies.getState().set({ scope: "module", id: module }, next))) patch(before);
}

/** Le dépôt où l’équipe partage un module fait ici, et l’état de ce partage. Sans partage : rien. */
export function useShareSection(moduleId: string): SettingsSection[] {
  const t = useT();
  const m = t.modules.installed;
  const module = useModules((state) => state.overview?.find((candidate) => candidate.module === moduleId));
  const share = module?.share;
  if (!share) return [];
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });
  return [
    {
      id: "share",
      title: t.modules.creator.team,
      statusColumn: true,
      settings: [
        {
          id: "repository",
          type: "item",
          label: share.url ?? m.shareStates.unlinked,
          description: [share.lastError, ...share.problems].filter(Boolean).join(" ") || undefined,
          tags: [
            !share.linked
              ? { label: m.shareStates.unlinked, tone: "neutral" as const }
              : share.lastError
                ? { label: m.shareStates.failed, tone: "danger" as const }
                : { label: m.shareStates.shared, tone: "success" as const },
          ],
          actions: share.linked
            ? [
                {
                  id: "run",
                  label: m.syncNow,
                  icon: <RefreshCw {...icon} />,
                  onPress: () => moduleActions.shareRun(moduleId).catch(failed(m.syncFailed)),
                },
                {
                  id: "unlink",
                  label: m.unlink,
                  confirm: { title: m.unlinkTitle(module.name), message: m.unlinkHint, confirmLabel: m.unlinkConfirm },
                  onPress: () => moduleActions.shareUnlink(moduleId).catch(failed(m.unlinkFailed)),
                },
              ]
            : [],
        },
      ],
    },
  ];
}

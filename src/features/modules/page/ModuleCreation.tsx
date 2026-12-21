/**
 * Morceaux de la création d’un module, partagés : l’agent qu’il impose (page de création, `creation/ModulePage`) et
 * sa rubrique Version (politique de mise à jour d’un module installé, publications d’un module fait ici), reprise par
 * la fenêtre d’un module installé. Rien ici n’écrit dans le dossier d’un skill.
 */
import { RefreshCw } from "lucide-react";
import type { SettingsSection } from "socle-ui";
import { messages, useT } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import type { ModuleSummary } from "../../../lib/types";
import { notify } from "../../../shell/notifications";
import type { Provider } from "../../agent/harness/types";
import { type ImposedAgent, setImposedAgent } from "../../agent/moduleAgent";
import type { ModelChoice } from "../../agent/panel/agentPreferences";
import { useAgentChoiceRow } from "../../agentSettings/AgentSettings";
import { POLICIES, type UpdatePolicy, usePolicies } from "../../updates/policy";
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

/** Change la politique d’un module : effet immédiat dans la liste des mises à jour, retour si le cœur refuse. */
async function setModulePolicy(module: string, next: UpdatePolicy | null) {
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
  if (!(await usePolicies.getState().set({ scope: "module", id: module }, next))) {
    patch(before);
    throw new Error(messages().modules.accounts.actionFailed);
  }
}

const INHERIT = "inherit";

/**
 * Rubrique Version : pour un module installé, sa politique de mise à jour et ce qui attend ; pour un module fait ici,
 * où il est publié et le dépôt de son équipe. Lue dans la fiche des modules et la réponse groupée des mises à jour.
 */
export function useVersionSections(moduleId: string): SettingsSection[] {
  const t = useT();
  const m = t.modules.installed;
  const c = t.modules.creator;
  const module = useModules((state) => state.overview?.find((candidate) => candidate.module === moduleId));
  const update = useModules((state) => state.updates.find((candidate) => candidate.module === moduleId));
  if (!module) return [];
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });
  const sections: SettingsSection[] = [];
  if (module.origin?.kind === "marketplace") {
    const [major, minor] = (update?.current ?? module.version).split(".");
    const line = major === "0" ? `0.${minor}` : (major ?? "");
    const inherited = update?.inheritedPolicy ?? "manual";
    const waiting =
      !update?.available || update.blocked
        ? null
        : update.pinned
          ? m.held(update.available)
          : update.major
            ? m.majorApproval(
                update.available,
                (update.approval ?? []).filter((reason) => !reason.startsWith("nouvelle version majeure")).join(", "),
              )
            : update.policy === "auto" && update.approval?.length
              ? m.approval(update.available, update.approval.join(", "))
              : c.available(update.available);
    sections.push({
      id: "version",
      settings: [
        { id: "current", type: "info", label: c.version, value: `v${module.version} · ${module.origin.name ?? ""}` },
        {
          id: "update-policy",
          type: "select",
          label: t.updates.policy,
          value: update?.ownPolicy ?? INHERIT,
          options: [
            { id: INHERIT, label: t.updates.likeMarketplace(t.updates.policies[inherited]) },
            ...POLICIES.map((policy) => ({ id: policy, label: t.updates.policies[policy] })),
          ],
          onChange: (id) => setModulePolicy(moduleId, id === INHERIT ? null : (id as UpdatePolicy)),
        },
        {
          id: "range",
          type: "info",
          label: t.modules.skillsTab.follows,
          value: update?.policy === "blocked" ? m.exactVersion(module.version) : m.majorLine(line),
        },
        ...(waiting ? [{ id: "waiting", type: "info" as const, label: c.update, value: waiting }] : []),
        ...(module.update?.blocked
          ? [
              {
                id: "blocked",
                type: "info" as const,
                label: c.update,
                value: m.blocked(module.update.available ?? "", module.update.blocked),
              },
            ]
          : []),
        ...(module.update?.sourceMissing
          ? [{ id: "source", type: "info" as const, label: c.marketplace, value: m.sourceMissing }]
          : []),
      ],
    });
  } else {
    sections.push({
      id: "publications",
      title: c.publishedOn,
      statusColumn: true,
      emptyMessage: c.notPublished,
      settings: (module.publications ?? []).map((publication, index) => ({
        id: `publication-${index}`,
        type: "item" as const,
        label: publication.marketplaceName,
        code: `v${publication.version}`,
        tags: publication.modified ? [{ label: t.modules.skillsTab.kept, tone: "warning" as const }] : [],
      })),
    });
  }
  const share = module.share;
  if (share)
    sections.push({
      id: "share",
      title: c.team,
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
    });
  return sections;
}

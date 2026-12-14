/**
 * Rubriques de création d’un module, pour qui le fabrique : ses pages, ses fonctions (avec leur provenance, leur
 * vérification, et les fonctions de son skill qu’il n’a pas reçues), ses automatisations, ses skills, ses données
 * d’exemple, sa version. `SettingsPage` dans le contenu de la page Plugins (`ModuleCreationPage`). L’usage (modèle,
 * comptes, dossiers, mise en route) reste dans Réglages → Modules. Rien ici n’écrit dans le dossier d’un skill : le
 * donner à l’agent ou non est un réglage d’Alfred.
 */
import {
  Activity,
  BookOpen,
  Bot,
  Clock,
  Database,
  FileText,
  FunctionSquare,
  RefreshCw,
  Sparkles,
  Tag,
} from "lucide-react";
import { useEffect, useState } from "react";
import { type Action, type Setting, type SettingsCategory, SettingsPage, type SettingsSection } from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../../i18n";
import type { ModuleSummary } from "../../../lib/types";
import { notify } from "../../../shell/notifications";
import { openActivity } from "../../activity/open";
import type { Provider } from "../../agent/harness/types";
import { type ImposedAgent, setImposedAgent } from "../../agent/moduleAgent";
import type { ModelChoice } from "../../agent/panel/agentPreferences";
import { useAgentChoiceRow } from "../../agentSettings/AgentSettings";
import { useSkills } from "../../skills/store";
import { POLICIES, type UpdatePolicy, usePolicies } from "../../updates/policy";
import { errorMessage } from "../api";
import { moduleActions, type SkillFunctionEntry, useModules } from "../store";
import { useModuleContent } from "./ModuleSettings";
import { openModules } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;

/** Cadence d’une planification, en mots. */
export function cadence(t: AlfredMessages, schedule: ModuleSummary["schedules"][number]): string {
  if (schedule.everyMinutes) return t.modules.access.everyMinutes(schedule.everyMinutes);
  if (schedule.everySeconds) return t.modules.access.everySeconds(schedule.everySeconds);
  if (schedule.at) return t.modules.access.dailyAt(schedule.at);
  return t.modules.catalog.onDemand;
}

/** Fonctions du skill que le module n’a pas reçues : refusées (la raison du cœur) ou scripts que rien ne décrit. */
export function skillLeftovers(
  t: AlfredMessages,
  skill: { name: string; described?: boolean; functions?: SkillFunctionEntry[] },
): SettingsSection | null {
  const c = t.modules.creation;
  const others = (skill.functions ?? []).filter((entry) => entry.state !== "exposed");
  if (others.length === 0 && skill.described !== false) return null;
  return {
    id: "skill-leftovers",
    title: c.leftovers(skill.name),
    description: skill.described === false ? c.notDescribed(skill.name) : c.leftoversHint,
    emptyMessage: c.noScript,
    settings: others.map((entry) => ({
      id: `skill-function:${entry.id}`,
      type: "item" as const,
      label: entry.id,
      description: entry.state === "refused" ? entry.reason : c.undescribedHint,
      code: entry.file,
      tags: [
        entry.state === "refused"
          ? { label: c.refused, tone: "warning" as const }
          : { label: c.undescribed, tone: "neutral" as const },
      ],
    })),
  };
}

/** Automatisations du module : planifications et webhooks, suivis dans Activité. */
function automationsSection(t: AlfredMessages, module: ModuleSummary): SettingsSection {
  const count = module.schedules.length + module.webhooks.length;
  return {
    id: "automations",
    emptyMessage: t.modules.catalog.noAutomation,
    actions: count
      ? [
          {
            id: "activity",
            label: t.modules.installed.followInActivity,
            icon: <Activity {...icon} />,
            primary: true,
            onPress: () => openActivity({ module: module.id }),
          },
        ]
      : undefined,
    settings: [
      ...module.schedules.map((schedule) => ({
        id: `schedule:${schedule.id}`,
        type: "item" as const,
        label: schedule.description || schedule.id,
        description: cadence(t, schedule),
        code: schedule.function,
      })),
      ...module.webhooks.map((webhook) => ({
        id: `webhook:${webhook.id}`,
        type: "item" as const,
        label: webhook.description || webhook.id,
        description: t.modules.access.kinds.webhook,
        code: webhook.function,
      })),
    ],
  };
}

/** Le skill du module (donné à l’agent ou non), puis les autres skills que l’agent de ses pages suit. */
function useSkillsSection(moduleId: string): SettingsSection {
  const t = useT();
  const m = t.modules.settings;
  const c = t.modules.creation;
  const entry = useModules((state) => state.overview?.find((candidate) => candidate.module === moduleId));
  const skill = entry?.skill;
  const others = (entry?.skills ?? []).filter((name) => name !== skill?.name);
  const skills = useSkills((state) => state.list);
  useEffect(() => {
    if ((skill || others.length) && !useSkills.getState().list) void useSkills.getState().load();
  }, [skill, others.length]);
  const delivered = skill ? skills?.space.find((candidate) => candidate.name === skill.name) : undefined;
  const toggle = (name: string, active: boolean) =>
    useSkills
      .getState()
      .setActive(name, active)
      .catch((failure: unknown) =>
        notify({ title: m.skillNotChanged, description: errorMessage(failure), tone: "error" }),
      );
  const open = (name: string): Action => ({
    id: "open",
    label: m.openSkill,
    icon: <BookOpen {...icon} />,
    onPress: () => openModules({ tab: "skills", entry: `space:${name}` }),
  });
  const rows: Setting[] = [
    ...(skill
      ? [
          {
            id: "skill",
            type: "item" as const,
            label: m.skill(skill.name),
            description: [c.mainSkillHint, skill.source ? m.skillSource(skill.source) : null, ...skill.problems]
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
                      onPress: () => toggle(delivered.name, !delivered.active),
                    },
                  ]
                : []),
              open(skill.name),
            ],
          },
        ]
      : []),
    ...others.map((name) => ({
      id: `skills:${name}`,
      type: "item" as const,
      label: m.skill(name),
      actions: [open(name)],
    })),
  ];
  return { id: "skills", emptyMessage: c.noSkill, settings: rows };
}

/** Rubriques de la vue Création, avec leurs sections ; l’édition d’un compte prend la rubrique Pages. */
export function useCreationCategories(module: ModuleSummary): SettingsCategory[] {
  const t = useT();
  const c = t.modules.creation;
  const content = useModuleContent(module.id);
  const skills = useSkillsSection(module.id);
  const skill = useModules((state) => state.overview?.find((candidate) => candidate.module === module.id)?.skill);
  // La fiche des modules (skill et ses fonctions) se lit en fond si personne ne l’a encore lue.
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
  }, []);
  const of = (test: (id: string) => boolean) => content.creation.filter((section) => test(section.id));
  const pages = content.editing ?? of((id) => id === "pages");
  const leftovers = skill ? skillLeftovers(t, skill) : null;
  const functions = [...of((id) => id.startsWith("functions:")), ...(leftovers ? [leftovers] : [])];
  const examples = of((id) => id === "examples");
  const version = useVersionSections(module.id);
  const agent = useImposedAgentSection(module);
  // Une section qui porte le nom de sa rubrique ne le répète pas.
  const untitled = (sections: SettingsSection[], label: string) =>
    sections.map((section) => (section.title === label ? { ...section, title: undefined } : section));
  return [
    {
      id: "pages",
      label: c.pages,
      icon: <FileText {...icon} />,
      sections: pages.length ? untitled(pages, c.pages) : [{ id: "pages", emptyMessage: c.noPage }],
    },
    {
      id: "functions",
      label: c.functions,
      icon: <FunctionSquare {...icon} />,
      sections: functions.length ? untitled(functions, c.functions) : [{ id: "functions", emptyMessage: c.noFunction }],
    },
    {
      id: "automations",
      label: c.automations,
      icon: <Clock {...icon} />,
      sections: [automationsSection(t, module)],
    },
    { id: "skills", label: c.skills, icon: <Sparkles {...icon} />, sections: [skills] },
    ...(examples.length
      ? [{ id: "examples", label: c.examples, icon: <Database {...icon} />, sections: examples }]
      : []),
    { id: "agent", label: t.modules.moduleAgent.title, icon: <Bot {...icon} />, sections: [agent] },
    ...(version.length
      ? [{ id: "version", label: t.modules.creator.version, icon: <Tag {...icon} />, sections: version }]
      : []),
  ];
}

/**
 * Rubrique Agent : ce que le créateur impose à l’agent du module, devant le choix de l’utilisateur. Harnais, modèle
 * et effort (mêmes menus que Réglages → Agent), puis l’autorisation ; l’autonomie totale ne s’impose pas.
 */
function useImposedAgentSection(module: ModuleSummary): SettingsSection {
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
function useVersionSections(moduleId: string): SettingsSection[] {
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

/** Les rubriques de création d’un module, dans le contenu (page de création, ou test). */
export function ModuleCreationContent({ module }: { module: ModuleSummary }) {
  const categories = useCreationCategories(module);
  const [selected, setSelected] = useState("pages");
  return (
    <SettingsPage
      groups={[{ id: "creation", categories }]}
      selectedId={categories.some((category) => category.id === selected) ? selected : "pages"}
      onSelectionChange={setSelected}
    />
  );
}

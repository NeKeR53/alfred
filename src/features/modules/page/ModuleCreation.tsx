/**
 * Vue « Création » d’un module, pour qui le fabrique : ouverte depuis sa fiche (Plugins → Modules, ou la même fiche
 * dans Réglages). `SettingsPage` dans un `Modal` `xl` (D-015), une rubrique par sujet : ses pages, ses fonctions (avec
 * leur provenance, leur vérification, et les fonctions de son skill qu’il n’a pas reçues), ses automatisations, ses
 * skills, ses données d’exemple. L’usage (modèle, comptes, dossiers, mise en route) reste dans Réglages → Modules.
 * Rien ici n’écrit dans le dossier d’un skill : le donner à l’agent ou non est un réglage d’Alfred.
 */
import { Activity, BookOpen, Clock, Database, FileText, FunctionSquare, Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import { type Action, Modal, type Setting, type SettingsCategory, SettingsPage, type SettingsSection } from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import type { ModuleSummary } from "../../../lib/types";
import { notify } from "../../../shell/notifications";
import { openActivity } from "../../activity/open";
import { useSkills } from "../../skills/store";
import { errorMessage } from "../api";
import { type SkillFunctionEntry, useModules } from "../store";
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
  const c = t.modules.creation;
  const count = module.schedules.length + module.webhooks.length;
  return {
    id: "automations",
    description: c.automationsHint,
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
      description: c.otherSkillHint,
      actions: [open(name)],
    })),
  ];
  return { id: "skills", description: c.skillsHint, emptyMessage: c.noSkill, settings: rows };
}

/** Rubriques de la vue Création, avec leurs sections ; l’édition d’un compte prend la rubrique Pages. */
function useCreationCategories(module: ModuleSummary): SettingsCategory[] {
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
  ];
}

/** Vue Création d’un module : se monte à l’ouverture, se démonte à la fermeture. */
export function ModuleCreation({ module, onClose }: { module: ModuleSummary; onClose: () => void }) {
  const t = useT();
  const categories = useCreationCategories(module);
  const [selected, setSelected] = useState("pages");
  return (
    <Modal
      isOpen
      size="xl"
      title={t.modules.creation.title(module.name)}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <SettingsPage
        groups={[{ id: "creation", categories }]}
        selectedId={categories.some((category) => category.id === selected) ? selected : "pages"}
        onSelectionChange={setSelected}
      />
    </Modal>
  );
}

/**
 * Ce que les écrans des skills partagent : états, lignes, actions (activer, importer, retirer). Réglages → Agent →
 * Skills et Plugins → Skills en sont deux vues ; chaque élément tient sur une ligne.
 */
import { type AlfredMessages, messages } from "../../i18n";
import { pickFolder } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { errorMessage } from "../modules/api";
import { openModules } from "../modules/page/open";
import type { SkillOffer } from "./offers";
import { type Skill, type SkillsList, skillsApi, useSkills } from "./store";

/** État d’un skill : une clé stable, en français ; son libellé suit la langue en cours (`SKILL_STATUS`). */
export type SkillStatus = "Actif" | "Inactif" | "Sur le poste" | "Importé" | "Disponible";

type SkillTone = "success" | "neutral" | "info";

const skillStatus = <Tone extends SkillTone>(id: keyof AlfredMessages["skills"]["statuses"], tone: Tone) => ({
  tone,
  get label() {
    return messages().skills.statuses[id];
  },
});

export const SKILL_STATUS = {
  Actif: skillStatus("active", "success"),
  Inactif: skillStatus("inactive", "neutral"),
  "Sur le poste": skillStatus("local", "info"),
  Importé: skillStatus("imported", "neutral"),
  Disponible: skillStatus("available", "info"),
} as const;

export interface SkillRow {
  /** `space:<nom>` pour un skill de l’espace, `local:<dossier>` pour un skill du poste. */
  id: string;
  name: string;
  description: string;
  origin: string;
  status: SkillStatus;
  skill: Skill;
  local: boolean;
  /** Skill actif pour l’espace (de l’espace, ou du poste sans import) : la valeur de l’interrupteur. */
  active: boolean;
  /** Skill disponible dans un marketplace de skills, pas encore installé. */
  offer?: SkillOffer;
  [key: string]: unknown;
}

export const spaceRowId = (name: string) => `space:${name}`;

function row(skill: Skill, local: boolean): SkillRow {
  const t = messages().skills;
  return {
    id: local ? `local:${skill.dir}` : spaceRowId(skill.name),
    name: skill.name,
    description: skill.description ?? "",
    origin: local
      ? `${skill.origin ?? t.originLocal} · ${skill.folder ?? ""}`
      : skill.source === "APM"
        ? `APM · ${skill.marketplace ?? skill.package ?? ""}`
        : skill.deliveredBy
          ? t.originModule(skill.deliveredBy)
          : t.originSpace,
    status: skill.active ? "Actif" : local ? (skill.inSpace ? "Importé" : "Sur le poste") : "Inactif",
    skill,
    local,
    active: skill.active,
  };
}

/** Les skills de l’espace, puis ceux du poste. */
export function skillRows(list: SkillsList): SkillRow[] {
  return [...list.space.map((skill) => row(skill, false)), ...list.local.map((skill) => row(skill, true))];
}

export function spaceRows(list: SkillsList): SkillRow[] {
  return list.space.map((skill) => row(skill, false));
}

export function localRows(list: SkillsList): SkillRow[] {
  return list.local.map((skill) => row(skill, true));
}

/** Résumé du pied de la liste : skills actifs, puis skills du poste à importer. */
export function skillsSummary(list: SkillsList): string[] {
  const active = list.space.filter((skill) => skill.active).length;
  const available = list.local.filter((skill) => !skill.inSpace).length;
  const t = messages().skills;
  return [active ? t.summaryActive(active) : "", available ? t.summaryLocal(available) : ""].filter(Boolean);
}

/**
 * Active ou désactive : effet immédiat, et notification si le cœur refuse. La promesse se résout dans les deux cas :
 * l’interrupteur d’une case reste « en cours » jusque-là, puis montre la valeur du store (revenue si refus).
 */
export function toggleSkill(skill: Skill, next = !skill.active): Promise<void> {
  // Un skill du poste (il a l’origine d’un harnais) s’active par son dossier, sans import.
  const store = useSkills.getState();
  return (skill.origin === undefined ? store.setActive(skill.name, next) : store.setLocalActive(skill.dir, next)).catch(
    (error) => {
      notify({
        title: next ? messages().skills.notActivated(skill.name) : messages().skills.notDeactivated(skill.name),
        description: errorMessage(error),
        tone: "error",
      });
    },
  );
}

/** Ouvre la fiche d’un skill de l’espace dans Plugins → Skills. */
export function openSkill(name: string) {
  openModules({ tab: "skills", entry: spaceRowId(name) });
}

async function importFrom(path: string) {
  const t = messages().skills;
  try {
    const skill = await skillsApi.import(path);
    notify({
      title: t.imported(skill.name),
      description: t.importedHint,
      tone: "success",
      action: { label: t.openCard, run: () => openSkill(skill.name) },
    });
  } catch (error) {
    notify({ title: t.importFailed, description: errorMessage(error), tone: "error" });
  }
}

/** « Importer un skill… » : choix d’un dossier qui contient un SKILL.md, puis copie dans l’espace. */
export async function chooseAndImportSkill() {
  const path = await pickFolder(messages().skills.pickFolder);
  if (path) await importFrom(path);
}

/** Importe un skill du poste dans l’espace. */
export function importLocalSkill(skill: Skill) {
  return importFrom(skill.dir);
}

/** Retire un skill de l’espace : son dossier part à la corbeille ; un skill APM est retiré par APM. */
export async function removeSkill(skill: Skill) {
  const t = messages().skills;
  try {
    await skillsApi.remove(skill.name);
    notify({
      title: t.removed(skill.name),
      description: skill.source === "APM" ? t.removedApm : t.removedTrash,
      tone: "success",
    });
  } catch (error) {
    notify({ title: t.removeFailed, description: errorMessage(error), tone: "error" });
  }
}

/**
 * « Créer un module pour ce skill » : un module sans page, qui donne au skill les comptes, le coffre, les accords et
 * le journal d’Alfred. Sa fiche s’ouvre ensuite dans Plugins → Modules, pour la configuration.
 */
export async function createSkillModule(skill: Skill) {
  const t = messages().skills;
  try {
    const { module } = await skillsApi.createModule(skill.name);
    notify({
      title: t.moduleCreated(module),
      description: t.moduleCreatedHint(skill.name),
      tone: "success",
    });
    openModules({ module });
  } catch (error) {
    notify({ title: t.moduleNotCreated, description: errorMessage(error), tone: "error" });
  }
}

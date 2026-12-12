/**
 * Ce que les écrans des skills partagent : états, lignes, actions (activer, importer, retirer). Réglages → Agent →
 * Skills et Plugins → Skills en sont deux vues ; chaque élément tient sur une ligne.
 */
import { pickFolder } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { errorMessage } from "../modules/api";
import { openModules } from "../modules/page/open";
import type { SkillOffer } from "./offers";
import { type Skill, type SkillsList, skillsApi, useSkills } from "./store";

export type SkillStatus = "Actif" | "Inactif" | "Sur le poste" | "Importé" | "Disponible";

export const SKILL_STATUS = {
  Actif: { label: "Actif", tone: "success" },
  Inactif: { label: "Inactif", tone: "neutral" },
  "Sur le poste": { label: "Sur le poste", tone: "info" },
  Importé: { label: "Importé", tone: "neutral" },
  Disponible: { label: "Disponible", tone: "info" },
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
  /** Skill de l’espace actif : la valeur de l’interrupteur. */
  active: boolean;
  /** Skill disponible dans un marketplace de skills, pas encore installé. */
  offer?: SkillOffer;
  [key: string]: unknown;
}

export const spaceRowId = (name: string) => `space:${name}`;

function row(skill: Skill, local: boolean): SkillRow {
  return {
    id: local ? `local:${skill.dir}` : spaceRowId(skill.name),
    name: skill.name,
    description: skill.description ?? "",
    origin: local
      ? `${skill.origin ?? "Poste"} · ${skill.folder ?? ""}`
      : skill.source === "APM"
        ? `APM · ${skill.marketplace ?? skill.package ?? ""}`
        : skill.deliveredBy
          ? `Module ${skill.deliveredBy}`
          : "Espace de travail",
    status: local ? (skill.inSpace ? "Importé" : "Sur le poste") : skill.active ? "Actif" : "Inactif",
    skill,
    local,
    active: !local && skill.active,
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
  return [
    active ? `${active} ${active > 1 ? "actifs" : "actif"}` : "",
    available ? `${available} sur le poste` : "",
  ].filter(Boolean);
}

/**
 * Active ou désactive : effet immédiat, et notification si le cœur refuse. La promesse se résout dans les deux cas :
 * l’interrupteur d’une case reste « en cours » jusque-là, puis montre la valeur du store (revenue si refus).
 */
export function toggleSkill(skill: Skill, next = !skill.active): Promise<void> {
  return useSkills
    .getState()
    .setActive(skill.name, next)
    .catch((error) => {
      notify({
        title: next ? `${skill.name} n’a pas été activé` : `${skill.name} n’a pas été désactivé`,
        description: errorMessage(error),
        tone: "error",
      });
    });
}

/** Ouvre la fiche d’un skill de l’espace dans Plugins → Skills. */
export function openSkill(name: string) {
  openModules({ tab: "skills", entry: spaceRowId(name) });
}

async function importFrom(path: string) {
  try {
    const skill = await skillsApi.import(path);
    notify({
      title: `${skill.name} importé`,
      description: "Il est inactif : activez-le pour que l’agent s’en serve.",
      tone: "success",
      action: { label: "Ouvrir la fiche", run: () => openSkill(skill.name) },
    });
  } catch (error) {
    notify({ title: "Import impossible", description: errorMessage(error), tone: "error" });
  }
}

/** « Importer un skill… » : choix d’un dossier qui contient un SKILL.md, puis copie dans l’espace. */
export async function chooseAndImportSkill() {
  const path = await pickFolder("Choisir le dossier d’un skill (avec son SKILL.md)");
  if (path) await importFrom(path);
}

/** Importe un skill du poste dans l’espace. */
export function importLocalSkill(skill: Skill) {
  return importFrom(skill.dir);
}

/** Retire un skill de l’espace : son dossier part à la corbeille ; un skill APM est retiré par APM. */
export async function removeSkill(skill: Skill) {
  try {
    await skillsApi.remove(skill.name);
    notify({
      title: `${skill.name} retiré`,
      description: skill.source === "APM" ? "APM l’a désinstallé." : "Son dossier est dans la corbeille.",
      tone: "success",
    });
  } catch (error) {
    notify({ title: "Retrait impossible", description: errorMessage(error), tone: "error" });
  }
}

/**
 * « Créer un module pour ce skill » : un module sans page, qui donne au skill les comptes, le coffre, les accords et
 * le journal d’Alfred. Sa fiche s’ouvre ensuite dans Plugins → Modules, pour la configuration.
 */
export async function createSkillModule(skill: Skill) {
  try {
    const { module } = await skillsApi.createModule(skill.name);
    notify({
      title: `Module ${module} créé`,
      description: `Il s’appuie sur le skill ${skill.name}. Ajoutez-y les comptes demandés.`,
      tone: "success",
    });
    openModules({ module });
  } catch (error) {
    notify({ title: "Module non créé", description: errorMessage(error), tone: "error" });
  }
}

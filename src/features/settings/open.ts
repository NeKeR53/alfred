import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useShell } from "../../shell/store";
import { openActivity } from "../activity/open";

/**
 * Adresse d’une vue des Réglages, gardée dans `activeTab` :
 * - `voix` : une rubrique, sur son premier onglet ;
 * - `modeles:autres` : un onglet d’une rubrique ;
 * - `module:<id>` : la page d’un module, dans « Modules » ;
 * - `<module>/<page>` : une page de module placée dans les Réglages, ouverte depuis la page de ce module.
 */
export const MODULE_SETTINGS_PREFIX = "module:";
/** La rubrique qui tient la page de chaque module. */
export const MODULES_RUBRIC = "modules";
export const START_RUBRIC = "premiers";

/** Anciens liens vers les Réglages, devenus la page Activité : Suivi ou Historique. */
const MOVED_TO_ACTIVITY: Record<string, "track" | "history"> = {
  automations: "track",
  scripts: "track",
  states: "track",
  journal: "history",
};

/** Anciennes rubriques (25 lignes, plus une par module) et la vue qui a pris leur place. Un ancien lien reste valable. */
const RENAMED: Record<string, string> = {
  todo: START_RUBRIC,
  start: START_RUBRIC,
  appearance: "apparence",
  themes: "apparence",
  shortcuts: "raccourcis",
  voice: "voix",
  background: "systeme",
  profile: "systeme",
  conversations: "modeles",
  "ai-models": "modeles:autres",
  "model-source": "modeles:autres",
  memory: "memoire",
  activity: "autos",
  access: "acces",
  transfer: MODULES_RUBRIC,
  "plugins:modules": MODULES_RUBRIC,
  "plugins:catalog": `${MODULES_RUBRIC}:decouvrir`,
  "plugins:skills": "skills",
  "plugins:accounts": "comptes",
  backups: "sauvegardes",
  space: "espaces",
  spaces: "espaces",
  history: "atelier",
  "text-editor": "atelier",
  diagnostic: "atelier",
};

/** Adresse actuelle d’une vue, depuis un ancien lien. */
export function currentSettingsTab(tab: string): string {
  return RENAMED[tab] ?? tab;
}

/** Ouvre les Réglages sur une vue. */
export function openSettings(tab: string) {
  const moved = MOVED_TO_ACTIVITY[tab];
  if (moved) return openActivity({ tab: moved });
  const shell = useShell.getState();
  if (shell.view.kind !== "settings") shell.setView({ kind: "settings" });
  shell.setActiveTab(SETTINGS_SECTION, currentSettingsTab(tab));
}

/** Ouvre la page d’un module dans les Réglages : tous ses réglages au même endroit. */
export function openModuleSettings(module: string) {
  openSettings(`${MODULE_SETTINGS_PREFIX}${module}`);
}

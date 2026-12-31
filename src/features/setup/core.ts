/** Commande `modules.setup` du backend (voir `src-tauri/src/accounts/setup.rs`) : ce qu’il reste à configurer par module. */
import { invoke, onNativeEvent } from "../../lib/native";
import type { AiSetupStep } from "../aiModels/api";

export type { AiSetupStep };

/**
 * Où en est un service dont le module a besoin :
 * - `missing` : aucun service n’y répond ;
 * - `incomplete` : le service existe, mais aucun compte n’est prêt (clé, approbation, connexion…) ;
 * - `untested` : un compte est prêt mais n’a pas été testé depuis sa dernière modification ;
 * - `failed` : les comptes prêts ont échoué à leur dernier test ;
 * - `ready` : un compte est prêt et son dernier test a réussi.
 */
export type SetupStepState = "missing" | "incomplete" | "untested" | "failed" | "ready";

export interface SetupStep {
  /** `module/besoin` : le module qui déclare le besoin (celui-ci ou l’une de ses dépendances). */
  key: string;
  module: string;
  moduleName: string;
  need: string;
  label: string;
  /** Aide du module : où trouver la clé, quel compte utiliser. */
  help: string;
  optional: boolean;
  /** Le module fournit le modèle du service (`clients[].client`) : il se crée en un clic. */
  hasTemplate: boolean;
  /** Service de l’espace qui répond au besoin, ou `null`. */
  client: string | null;
  state: SetupStepState;
}

/**
 * Un skill dont le module (ou l’une de ses dépendances) a besoin. Alfred ne l’écrit ni ne le modifie jamais : le
 * parcours l’installe tel quel depuis un marketplace de skills, à la demande de l’utilisateur. `missing` : le module
 * n’est pas utilisable.
 */
export interface SkillSetupStep {
  /** `module/skill:nom`. */
  key: string;
  module: string;
  moduleName: string;
  skill: string;
  state: "ready" | "missing";
}

export interface ModuleSetup {
  module: string;
  name: string;
  description: string;
  /** Texte d’accueil du module (`setup.welcome`), ou vide. */
  welcome: string;
  /** Installé depuis un marketplace (lecture seule). */
  installed: boolean;
  /** Tout l’essentiel est renseigné et testé : les services non facultatifs sont prêts. */
  ready: boolean;
  steps: SetupStep[];
  /** Modèles d’IA dont le module a besoin. */
  aiSteps?: AiSetupStep[];
  /** Skills dont le module dépend. */
  skillSteps?: SkillSetupStep[];
  /** Avertissements pour l’éditeur du module (une clé lisible dans `module.json`). */
  warnings?: string[];
}

/** Un accès accordé par la fin du parcours : les fonctions de `module` peuvent joindre le compte `client`. */
export interface SetupGrant {
  module: string;
  moduleName: string;
  need: string;
  client: string;
  label: string;
  /** Accordé à l’instant (et pas déjà avant). */
  new: boolean;
}

/**
 * Fin du parcours : les fonctions du module et de ses dépendances reçoivent l’accès aux comptes de leurs besoins, pour
 * que la page s’ouvre sans question d’accès (`setup.grant`, `src-tauri/src/accounts/setup.rs`).
 */
export const grantSetup = (module: string) =>
  invoke<{ granted: SetupGrant[] }>("setup.grant", { module }).then((result) => result.granted);

export const getSetup = (module?: string) =>
  invoke<{ modules: ModuleSetup[] }>("modules.setup", module ? { module } : {}).then((result) => result.modules);

export const core = {
  skillsApmStatus: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("skillsApm.status", ...args),
};

export const coreEvents = {
  onboardingOpen: (handler: (payload: unknown) => void) => onNativeEvent("onboarding:open", handler),
};

/** Nom choisi par l’appelant (événement qui dépend d’une donnée). */
export { onNativeEvent as onCoreEvent } from "../../lib/native";

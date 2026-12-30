/** Commande `modules.setup` du backend (voir `src-tauri/src/accounts/setup.rs`) : ce qu’il reste à configurer par module. */
import { invoke, onNativeEvent } from "../../lib/native";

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

/** Une capacité d’IA que le module déclare (`ai` de son `module.json`), et ce qui la fait tourner. */
export interface AiSetupStep {
  /** `module/ai:capacité`. */
  key: string;
  module: string;
  capability: string;
  label: string;
  help: string;
  optional: boolean;
  state: "ready" | "missing";
  /**
   * Ce qui l’a décidé : `module` (le choix forcé pour ce module), `recommended` (le modèle recommandé par le
   * module), `capability` (le réglage de la fonctionnalité), `default` (le réglage par défaut), `service` (le
   * service IA d’Alfred), `local` (le modèle installé), `publisher` (le service par défaut du module), `none`.
   */
  via: "module" | "recommended" | "capability" | "default" | "service" | "local" | "publisher" | "secret" | "none";
  /** Module secret : seuls les modèles secrets servent ; `via: "secret"` quand aucun ne convient. */
  secret?: boolean;
  /** Le fournisseur qui sert est-il secret ? */
  providerSecret?: boolean | null;
  provider: "local" | "remote" | "managed" | null;
  model: string | null;
  host: string | null;
  /** Nom du service IA d’Alfred, s’il propose la capacité. */
  service: string | null;
  localReady: boolean;
  /** Alfred sait télécharger son modèle local. */
  localInstallable: boolean;
  /** Service proposé par l’éditeur du module. */
  publisher: { host: string; model: string } | null;
  /** Modèle recommandé par le module (`ai[].recommended`) ; `usable` faux : il manque quelque chose (clé, modèle local). */
  recommended: { mode: "remote" | "local"; host: string | null; model: string; usable: boolean } | null;
  /** Ce que donnent le réglage de la fonctionnalité et le réglage par défaut. */
  general: { provider: "local" | "remote" | "managed" | null; host: string | null; model: string | null };
  /** Choix rangé pour ce module ; la clé n’est jamais renvoyée. */
  choice: { mode: string; baseUrl: string; model: string; hasKey: boolean };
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

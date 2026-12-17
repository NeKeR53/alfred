/** Commande `modules.setup` du backend (voir `src-tauri/src/setup.rs`) : ce qu’il reste à configurer par module. */
import { messages } from "../../i18n";
import { invoke } from "../../lib/native";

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
 * que la page s’ouvre sans question d’accès (`setup.grant`, `src-tauri/src/setup.rs`).
 */
export const grantSetup = (module: string) =>
  invoke<{ granted: SetupGrant[] }>("setup.grant", { module }).then((result) => result.granted);

export const getSetup = (module?: string) =>
  invoke<{ modules: ModuleSetup[] }>("modules.setup", module ? { module } : {}).then((result) => result.modules);

/** Comptes d’un service, pour dire lesquels attendent : nom et dernier test. */
export interface SetupAccount {
  label: string;
  status: string;
  lastTest?: { ok: boolean } | null;
}

/** « A », « A et B », « A, B et C ». */
const joined = (items: string[]) =>
  items.length < 2 ? (items[0] ?? "") : `${items.slice(0, -1).join(", ")}${messages().setup.and}${items.at(-1)}`;

/**
 * Ce qu’il reste à faire, en mots simples, pour la fiche d’un module, compte par compte quand on les connaît :
 * « Comptes Prefect à tester : Prod et Recette. », « Test échoué pour Prefect : Prod. », « Compte Jira à ajouter. ».
 * `accountsOf` rend les comptes du service d’une étape.
 */
export function remainingSummary(setup: ModuleSetup, accountsOf?: (step: SetupStep) => SetupAccount[]): string {
  const left = setup.steps.filter((step) => !step.optional && step.state !== "ready");
  const models = (setup.aiSteps ?? []).filter((step) => !step.optional && step.state !== "ready");
  const skills = (setup.skillSteps ?? []).filter((step) => step.state !== "ready");
  const t = messages().setup;
  if (left.length === 0 && models.length === 0 && skills.length === 0) return t.allReady;
  const modelText = models.map((step) => t.modelToChoose(step.label));
  return [
    ...skills.map((step) => t.skillToInstall(step.skill)),
    ...left.map((step) => {
      const accounts = accountsOf?.(step) ?? [];
      const ready = accounts.filter((account) => account.status === "ready");
      if (step.state === "untested") {
        const names = ready.filter((account) => !account.lastTest).map((account) => account.label);
        return names.length > 0
          ? t.accountsToTest(step.label, joined(names), names.length)
          : t.accountToTest(step.label);
      }
      if (step.state === "failed") {
        const names = ready.filter((account) => account.lastTest?.ok === false).map((account) => account.label);
        return names.length > 0 ? t.testFailedFor(step.label, joined(names), names.length) : t.testFailed(step.label);
      }
      if (step.state === "incomplete") return t.toFinish(step.label);
      return t.toAdd(step.label);
    }),
    ...modelText,
  ].join(" ");
}

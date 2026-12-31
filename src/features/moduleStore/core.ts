/** Commandes `marketplace.*` du backend (voir `src-tauri/src/marketplace/mod.rs`) et leurs modèles. */
import { type AlfredMessages, messages } from "../../i18n";
import { invoke, onNativeEvent } from "../../lib/native";
import type { ClientNeed, Requirement } from "../../lib/types";
import type { UpdatePolicy } from "../../shell/updatePolicy";

export interface Marketplace {
  id: string;
  url: string;
  name: string;
  addedAt: string;
  lastChecked: string | null;
  /** Dernier échec de rafraîchissement, ou clone local absent. */
  error?: string;
  /** Sortie de git de ce dernier échec, sans identifiants. */
  errorDetail?: string;
}

type AccessKind = "module" | "tables" | "client" | "tool" | "webhook" | "schedule";

/** Ce qu’un module demande au-delà de ses pages : client, fonction proposée aux agents, webhook, planification. */
export interface ModuleAccess {
  kind: AccessKind;
  id: string;
  label: string;
}

/** Ce que l’installation ou la mise à jour d’un module fait d’une de ses dépendances. */
export interface DependencyStep {
  module: string;
  name: string;
  /** `install` : absente, importée et masquée du menu ; `update` : mise à jour, sans changer de version majeure. */
  action: "install" | "update";
  version: string;
}

interface ModuleChanges {
  pagesAdded: string[];
  pagesRemoved: string[];
  functionsAdded: string[];
  functionsRemoved: string[];
  newAccesses: ModuleAccess[];
}

/** État d’un module installé (non détaché) vis-à-vis de son marketplace. */
export interface ModuleUpdate {
  module: string;
  name: string;
  current: string;
  /** Version proposée, ou `null` quand le module est à jour ou sans dépôt. */
  available: string | null;
  pinned: boolean;
  /** Le marketplace d’origine n’est plus branché. */
  sourceMissing: boolean;
  /** Le marketplace est branché mais ne propose plus ce module. */
  withdrawn: boolean;
  marketplace: string | null;
  marketplaceName: string | null;
  /** Adresse git d’origine. */
  source: string;
  notes: string;
  changes: ModuleChanges;
  /** Dépendances installées ou mises à jour avec la nouvelle version. */
  dependencies: DependencyStep[];
  /** Ce qui empêche la mise à jour (dépendance introuvable, figée…), ou `null`. */
  blocked: string | null;
  locallyModified: boolean;
  /** L’utilisateur a accepté de le modifier sur place. */
  edited: boolean;
  /** Politique de mise à jour qui s’applique (la sienne, sinon celle de son marketplace). */
  policy?: UpdatePolicy;
  /** Sa politique propre (figé : « blocked »), ou `null` : il reprend celle de son marketplace. */
  ownPolicy?: UpdatePolicy | null;
  inheritedPolicy?: UpdatePolicy;
  /** Ce qui demande l’accord avant une mise à jour automatique (fonction ajoutée ou changée, nouvel accès). */
  approval?: string[];
  /** Une version d’avant est gardée : « Revenir à la version d’avant ». */
  rollback?: boolean;
  /** La version disponible change de version majeure (2.0.0 après 1.4.2) : l’accord est toujours demandé. */
  major?: boolean;
}

export interface CatalogModule {
  id: string;
  name: string;
  /** Manifeste illisible : le module est listé mais ne peut pas être installé. */
  error?: string;
  version?: string;
  description?: string;
  pages?: Array<{ id: string; title: string; description: string }>;
  /** `effect` : la fonction lit seulement (`read`) ou modifie (`write`) ; absent quand le module ne le dit pas. */
  functions?: Array<{ id: string; description: string; tool: boolean; effect?: "read" | "write" | null }>;
  clients?: ClientNeed[];
  webhooks?: Array<{ id: string; description: string; function: string }>;
  schedules?: Array<{
    id: string;
    description: string;
    function: string;
    everyMinutes?: number;
    everySeconds?: number;
    at?: string;
  }>;
  tools?: Array<{ id: string; description: string }>;
  /** Module dont celui-ci lit les données (`x` pour un module `x-ajouts`). */
  extends?: string | null;
  /** Modules dont celui-ci utilise les fonctions et les clients. */
  requires?: Requirement[];
  /** Skill dont le module dépend : jamais livré avec lui, il s’installe avant de s’en servir. */
  skill?: string | null;
  /** Autres skills dont le module dépend. */
  skills?: string[];
  /** Dépendances que l’installation pose ou met à jour, depuis le même marketplace. */
  dependencies?: DependencyStep[];
  /** Ce qui empêche l’installation (dépendance introuvable, trop ancienne…). */
  blocked?: string;
  /** Version installée depuis ce marketplace, ou `null`. */
  installed?: string | null;
  /** Un module de même identifiant existe déjà dans l’espace de travail sans venir de ce marketplace. */
  conflict?: boolean;
  /** Module développé dans cet espace de travail et publié sur ce marketplace : version publiée et version locale. */
  own?: { version: string; local: string } | null;
  notes?: string;
}

/** Dernière publication d’un module développé dans l’espace de travail. */
export interface ModulePublication {
  module: string;
  /** Marketplace branché qui l’a reçue, ou `null` s’il n’est plus branché. */
  marketplace: string | null;
  marketplaceName: string | null;
  /** Adresse git du marketplace. */
  source: string;
  version: string;
  /** Le module a changé depuis cette publication. */
  modified: boolean;
}

export interface PublishProblem {
  file: string;
  line?: number;
  column?: number;
  message: string;
}

export interface UpdateAllResult {
  updated: Array<{ module: string; name: string; from: string; to: string; already?: boolean }>;
  failed: Array<{ module: string; name: string; message: string }>;
}

/** Une ligne du plan de « Tout mettre à jour ». */
interface PlannedModule {
  module: string;
  name: string;
  from: string;
  to: string;
}

/** Plan de « Tout mettre à jour », après rafraîchissement des marketplaces : rien n’est encore changé. */
export interface UpdatePlan {
  /** Mis à jour, chacun avec ses dépendances. */
  update: Array<PlannedModule & { dependencies: DependencyStep[]; notes: string; marketplaceName: string | null }>;
  /** Modifiés sur place : laissés de côté ; `files` : fichiers changés, `null` si inconnus. */
  kept: Array<PlannedModule & { files: string[] | null; edited: boolean }>;
  /** Bloqués, avec la raison. */
  blocked: Array<PlannedModule & { reason: string }>;
  /** Figés : signalés, jamais mis à jour en lot. */
  pinned: PlannedModule[];
  /** Marketplaces qui n’ont pas pu être rafraîchis. */
  unreachable: Array<{ marketplace: string; name: string; message: string }>;
}

/** Ce qu’il faut savoir pour publier un module sur un marketplace. */
export interface PublishInfo {
  module: string;
  name: string;
  /** Version locale. */
  local: string;
  /** Dernière version publiée sur ce marketplace, ou `null`. */
  published: string | null;
  /** Version proposée. */
  version: string;
  /** Entrées du CHANGELOG.md du module plus récentes que la version publiée. */
  notes: string;
  /** Fichiers changés depuis la dernière publication ; `null` si jamais publié ici ou inconnus. */
  changedFiles: string[] | null;
  /** Changé depuis la dernière publication (vrai si jamais publié ici). */
  modified: boolean;
  publishedHere: boolean;
  /** Modules dont il dépend. */
  requires: string[];
}

export const marketplaceApi = {
  list: () => invoke<Marketplace[]>("marketplace.list"),
  add: (url: string) => invoke<Marketplace>("marketplace.add", { url }),
  remove: (id: string) => invoke<null>("marketplace.remove", { id }),
  refresh: (id?: string) => invoke<Marketplace[]>("marketplace.refresh", id ? { id } : {}),
  modules: (id: string) => invoke<CatalogModule[]>("marketplace.modules", { id }),
  publications: () => invoke<ModulePublication[]>("marketplace.publications"),
  /** `version` : version vue ; une autre version arrivée entre-temps refuse l’import. */
  install: (marketplace: string, module: string, version?: string) =>
    invoke("marketplace.install", { marketplace, module, ...(version ? { version } : {}) }),
  updates: (refresh: boolean) => invoke<ModuleUpdate[]>("marketplace.updates", { refresh }),
  /** `version` : version vue ; `refresh: false` quand un plan vient de rafraîchir les marketplaces. */
  update: (module: string, options: { replaceChanges?: boolean; version?: string; refresh?: boolean } = {}) =>
    invoke<{ from: string; to: string; dependencies: DependencyStep[] }>("marketplace.update", {
      module,
      replaceChanges: options.replaceChanges ?? false,
      ...(options.version ? { version: options.version } : {}),
      refresh: options.refresh ?? true,
    }),
  updatePlan: () => invoke<UpdatePlan>("marketplace.updatePlan"),
  updateAll: (modules: Array<{ module: string; version: string }>) =>
    invoke<UpdateAllResult>("marketplace.updateAll", { modules }),
  pin: (module: string, pinned: boolean) => invoke("marketplace.pin", { module, pinned }),
  rollback: (module: string) =>
    invoke<{ module: string; from: string; to: string }>("marketplace.rollback", { module }),
  detach: (module: string) => invoke("marketplace.detach", { module }),
  allowEdits: (module: string) => invoke("marketplace.allowEdits", { module }),
  uninstall: (module: string, deleteData: boolean) => invoke("marketplace.uninstall", { module, deleteData }),
  publish: (module: string, marketplace: string, version: string, notes: string) =>
    invoke<{ version: string; commit: string }>("marketplace.publish", { module, marketplace, version, notes }),
  suggestVersion: (module: string, marketplace: string) =>
    invoke<PublishInfo>("marketplace.suggestVersion", { module, marketplace, refresh: true }),
};

/** Problèmes précis (fichier, ligne) renvoyés par une publication refusée ; vide pour toute autre erreur. */
export function publishProblems(error: unknown): PublishProblem[] {
  const detail = (error as { detail?: { problems?: unknown } } | null)?.detail;
  return Array.isArray(detail?.problems) ? (detail.problems as PublishProblem[]) : [];
}

/** Accès demandés par un module du catalogue, dans l’ordre où l’écran d’installation les présente. */
export function catalogAccesses(module: CatalogModule, t: AlfredMessages = messages()): ModuleAccess[] {
  const label = (text: string | undefined, id: string) => (text?.trim() ? text.trim() : id);
  return [
    // Un module `x-ajouts` lit les données du module `x` : c’est un accès comme un autre.
    ...(module.extends
      ? [
          {
            kind: "tables" as const,
            id: module.extends,
            label: t.modules.access.readsData(module.extends),
          },
        ]
      : []),
    ...(module.requires ?? []).map((requirement) => ({
      kind: "module" as const,
      id: requirement.module,
      label: t.modules.access.requires(
        requirement.module,
        requirement.minVersion
          ? t.modules.access.minVersion(
              requirement.minVersion,
              requirement.minVersion.trim().replace(/^v/, "").split(".")[0] ?? "",
            )
          : "",
      ),
    })),
    ...(module.clients ?? []).map((client) => ({
      kind: "client" as const,
      id: client.id,
      label: label(client.label, client.id),
    })),
    ...(module.tools ?? []).map((tool) => ({
      kind: "tool" as const,
      id: tool.id,
      label: label(tool.description, tool.id),
    })),
    ...(module.webhooks ?? []).map((webhook) => ({
      kind: "webhook" as const,
      id: webhook.id,
      label: label(webhook.description, webhook.id),
    })),
    ...(module.schedules ?? []).map((schedule) => {
      const cadence = schedule.everyMinutes
        ? ` (${t.modules.access.everyMinutes(schedule.everyMinutes)})`
        : schedule.everySeconds
          ? ` (${t.modules.access.everySeconds(schedule.everySeconds)})`
          : schedule.at
            ? ` (${t.modules.access.dailyAt(schedule.at)})`
            : "";
      return {
        kind: "schedule" as const,
        id: schedule.id,
        label: `${label(schedule.description, schedule.id)}${cadence}`,
      };
    }),
  ];
}

export const core = {
  cliChoose: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("cli.choose", ...args),
  cliInstallScoop: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("cli.installScoop", ...args),
  cliList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("cli.list", ...args),
  foldersGrant: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("folders.grant", ...args),
  foldersList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("folders.list", ...args),
  modulesCheck: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("modules.check", ...args),
  modulesCreatorStatus: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("modules.creatorStatus", ...args),
  modulesFeatures: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("modules.features", ...args),
  modulesMerge: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("modules.merge", ...args),
  modulesOverview: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("modules.overview", ...args),
  modulesSplit: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("modules.split", ...args),
  modulesSplitPlan: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("modules.splitPlan", ...args),
  teamSyncLink: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("teamSync.link", ...args),
  teamSyncRun: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("teamSync.run", ...args),
  teamSyncUnlink: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("teamSync.unlink", ...args),
};

export const coreEvents = {
  functionsTested: (handler: (payload: unknown) => void) => onNativeEvent("functions:tested", handler),
};

/** Nom choisi par l’appelant (commande qui dépend d’une donnée). */
export { invoke as callCore, onNativeEvent as onCoreEvent } from "../../lib/native";

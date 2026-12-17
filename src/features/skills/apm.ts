/**
 * Skills APM : la seule couche qui appelle `skillsApm.*` du cœur (`skills_apm.rs`). APM (Agent Package Manager)
 * télécharge des skills depuis un marketplace de skills ou l’adresse d’un dépôt ; ils arrivent inactifs dans l’espace.
 *
 * Chemin de chargement :
 * - premier affichage : état et marketplaces valent `undefined` ; la fenêtre et les onglets s’affichent sans attendre ;
 * - l’état d’APM (installé, jetons, mises à jour en attente) est une lecture locale ; les catalogues des marketplaces
 *   viennent du cache d’APM, relus sur le réseau seulement s’ils manquent ou sur demande ;
 * - relecture à l’événement `skills:changed` ; la dernière valeur reste affichée ;
 * - panne : `failure` garde le message, jamais une liste vide à la place.
 */
import { create } from "zustand";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import type { UpdatePolicy } from "../updates/policy";

export type ApmHost = "github" | "gitlab" | "ado";

export interface ApmUpdate {
  package: string;
  skills: string[];
  from: string;
  to: string;
  functions: string[];
  scripts: string[];
  modified: string[];
  /** Politique du paquet : la plus stricte de celles de ses skills. */
  policy?: UpdatePolicy | null;
  /** Versions sémantiques, si le paquet a des tags (sinon `from` et `to` sont des commits). */
  fromVersion?: string | null;
  toVersion?: string | null;
  /** Nouvelle version majeure, hors de la plage suivie : l’accord est toujours demandé. */
  major?: boolean;
}

export interface ApmStatus {
  installed: boolean;
  version?: string | null;
  /** Programme APM utilisé, et d’où il vient : chemin réglé, APM du poste, ou installé par Alfred pour lui seul. */
  path?: string | null;
  origin?: "configured" | "desk" | "alfred" | null;
  configured?: string | null;
  minimum?: string;
  tooOld?: boolean;
  uv: boolean;
  tokens: Record<ApmHost, { label: string; saved: boolean; createUrl: string }>;
  updates: {
    pending: ApmUpdate[];
    kept: ApmUpdate[];
    /** Versions plus récentes d’un paquet en « Bloquée » : vues, jamais appliquées. */
    held?: ApmUpdate[];
    applied?: ApmUpdate[];
    checkedAt: number | null;
  };
}

export interface ApmPlugin {
  name: string;
  description?: string | null;
  skills: string[];
  install: string;
}

export interface ApmMarketplace {
  name: string;
  url?: string | null;
  description?: string | null;
  plugins: ApmPlugin[];
  error?: string | null;
}

export interface ApmInstalled {
  skills: string[];
  hidden: string[];
}

interface ApmState {
  status: ApmStatus | undefined;
  marketplaces: ApmMarketplace[] | undefined;
  failure: string | undefined;
  marketplacesFailure: string | undefined;
  checking: boolean;
  loadStatus: () => Promise<void>;
  loadMarketplaces: (refresh?: boolean) => Promise<void>;
}

let statusRequest = 0;
let marketRequest = 0;

export const useApm = create<ApmState>((set) => ({
  status: undefined,
  marketplaces: undefined,
  failure: undefined,
  marketplacesFailure: undefined,
  checking: false,
  loadStatus: async () => {
    const mine = ++statusRequest;
    try {
      const status = await invoke<ApmStatus>("skillsApm.status");
      if (mine === statusRequest) set({ status, failure: undefined });
    } catch (error) {
      if (mine === statusRequest) set({ failure: errorMessage(error) });
    }
  },
  loadMarketplaces: async (refresh = false) => {
    const mine = ++marketRequest;
    try {
      const result = await invoke<{ installed: boolean; marketplaces: ApmMarketplace[] }>("skillsApm.marketplaces", {
        refresh,
      });
      if (mine === marketRequest) set({ marketplaces: result.marketplaces, marketplacesFailure: undefined });
    } catch (error) {
      if (mine === marketRequest) set({ marketplacesFailure: errorMessage(error) });
    }
  },
}));

export const apmApi = {
  setup: () => invoke<{ installed: boolean }>("skillsApm.setup"),
  /** Règle le chemin d’APM (vide : le retire) ; le cœur vérifie qu’il répond. */
  setPath: (path: string) => invoke<{ saved: boolean }>("skillsApm.setPath", { path }),
  /** Arrête APM ou uv en cours (et ce qui attend son tour), avec leurs descendants : la demande en cours répond « Annulé ». */
  cancel: () => invoke<{ stopped: number }>("skillsApm.cancel"),
  install: (source: string, skills: string[] = []) => invoke<ApmInstalled>("skillsApm.install", { source, skills }),
  addMarketplace: async (source: string) => {
    const result = await invoke<{ marketplaces: ApmMarketplace[] }>("skillsApm.addMarketplace", { source });
    useApm.setState({ marketplaces: result.marketplaces, marketplacesFailure: undefined });
    return result.marketplaces;
  },
  removeMarketplace: async (name: string) => {
    const result = await invoke<{ marketplaces: ApmMarketplace[] }>("skillsApm.removeMarketplace", { name });
    useApm.setState({ marketplaces: result.marketplaces });
  },
  setToken: (host: ApmHost, token: string) => invoke("skillsApm.setToken", { host, token }),
  deleteToken: (host: ApmHost) => invoke("skillsApm.deleteToken", { host }),
  checkUpdates: async () => {
    useApm.setState({ checking: true });
    try {
      await invoke("skillsApm.checkUpdates");
    } finally {
      useApm.setState({ checking: false });
      void useApm.getState().loadStatus();
    }
  },
  acceptUpdate: (pkg: string, major = false) => invoke("skillsApm.acceptUpdate", { package: pkg, major }),
  rollback: () => invoke("skillsApm.rollback"),
};

let users = 0;
let stop: (() => void) | undefined;

/**
 * Lit l’état d’APM (une fois, quel que soit le nombre d’écrans) et le relit à chaque changement des skills. Les
 * marketplaces de skills sont à chaque espace : un autre espace ouvert relit les siens (l’ancienne liste reste
 * affichée jusqu’à la réponse).
 */
export function startApm(): () => void {
  users += 1;
  if (users === 1) {
    const reload = () => void useApm.getState().loadStatus();
    const switched = () => {
      reload();
      if (useApm.getState().marketplaces !== undefined) void useApm.getState().loadMarketplaces();
    };
    const unlisten = [onNativeEvent("skills:changed", reload), onNativeEvent("space:switched", switched)];
    reload();
    stop = () => {
      for (const off of unlisten) off();
    };
  }
  return () => {
    users -= 1;
    if (users === 0) {
      stop?.();
      stop = undefined;
    }
  };
}

/** Mise à jour en attente pour ce skill, dans sa plage (la même version majeure), s’il y en a une. */
export function pendingUpdate(status: ApmStatus | undefined, skill: string): ApmUpdate | undefined {
  return status?.updates.pending.find((update) => !update.major && update.skills.includes(skill));
}

/** Nouvelle version majeure de ce skill : elle attend toujours l’accord, même en Automatique. */
export function majorUpdate(status: ApmStatus | undefined, skill: string): ApmUpdate | undefined {
  return status?.updates.pending.find((update) => update.major && update.skills.includes(skill));
}

/** Version plus récente, non appliquée : le skill est en « Bloquée ». */
export function heldUpdate(status: ApmStatus | undefined, skill: string): ApmUpdate | undefined {
  return status?.updates.held?.find((update) => update.skills.includes(skill));
}

/** Une fonction ajoutée ou changée : l’accord est demandé, quelle que soit la politique. */
export const needsApproval = (update: ApmUpdate) =>
  Boolean(update.major) || update.functions.length > 0 || update.scripts.length > 0;

/** Mise à jour refusée : des fichiers du skill ont changé sur place. */
export function keptUpdate(status: ApmStatus | undefined, skill: string): ApmUpdate | undefined {
  return status?.updates.kept.find((update) => update.skills.includes(skill));
}
